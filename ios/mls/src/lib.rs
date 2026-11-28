// One member's side of a table's voice group, for the iPhone app (P5D.9): the
// same design as the site's `web/src/lib/voice/group.ts`, on mls-rs instead of
// ts-mls, so that an app and a page are members of one group.
//
//   - The first person creates the group, naming the voice service as its one
//     external sender. Everyone after joins by an external commit from the
//     GroupInfo the service holds.
//   - The service proposes the removal of whoever left. The remaining member
//     with the lowest leaf commits it; if they do not, the next one does.
//   - A member applies only what this design sends: a removal the service
//     signed, a commit of such removals, and a newcomer's external commit.
//
// Ciphersuite 0x0001 (X25519, AES-128-GCM, SHA-256, Ed25519), basic
// credentials whose identity is `seat:player`, and handshake messages as
// public messages, as ts-mls sends them. `ffi.rs` is the C interface Swift
// calls; `src/bin/peer.rs` is a driver the interop check runs from Node.

pub mod ffi;

use std::collections::BTreeSet;
use std::fmt;

use mls_rs::client_builder::{BaseConfig, WithCryptoProvider, WithIdentityProvider, WithMlsRules};
use mls_rs::error::{AnyError, IntoAnyError, MlsError};
use mls_rs::extension::built_in::ExternalSendersExt;
use mls_rs::group::GroupContext;
use mls_rs::group::proposal::{BorrowedProposal, Proposal};
use mls_rs::group::{CommitEffect, ReceivedMessage, Roster, Sender};
use mls_rs::identity::SigningIdentity;
use mls_rs::identity::basic::{BasicCredential, BasicIdentityProvider};
use mls_rs::mls_rs_codec::{MlsDecode, MlsEncode};
use mls_rs::mls_rules::{
    CommitDirection, CommitOptions, CommitSource, EncryptionOptions, ProposalBundle,
};
use mls_rs::{
    CipherSuite, CipherSuiteProvider, Client, CryptoProvider, ExtensionList, Group, MlsMessage,
    MlsRules,
};
use mls_rs_crypto_rustcrypto::RustCryptoProvider;

pub const CIPHERSUITE: CipherSuite = CipherSuite::CURVE25519_AES128;
/// The credential the voice service signs its removals under.
pub const SERVICE_NAME: &str = "rivermind-poker-voice";
/// RFC 9605 section 5.2: the label an epoch's SFrame base key is exported under.
pub const BASE_KEY_LABEL: &[u8] = b"SFrame 1.0 Base Key";
/// An SFrame base key for AES-128-GCM.
pub const KEY_BYTES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl IntoAnyError for Error {
    fn into_dyn_error(self) -> Result<Box<dyn std::error::Error + Send + Sync>, Self> {
        Ok(Box::new(self))
    }
}

impl From<MlsError> for Error {
    fn from(error: MlsError) -> Self {
        Error(format!("mls: {error}"))
    }
}

impl From<AnyError> for Error {
    fn from(error: AnyError) -> Self {
        Error(format!("mls: {error}"))
    }
}

fn fail<T>(message: &str) -> Result<T, Error> {
    Err(Error(message.to_owned()))
}

/// Who a leaf says it is: a player's public reference and the seat they hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub player: String,
    pub seat: u16,
}

impl Identity {
    pub fn encode(&self) -> Vec<u8> {
        format!("{}:{}", self.seat, self.player).into_bytes()
    }

    /// The same rule as group.ts's `decodeIdentity`: `^(0|[1-9]\d{0,2}):(.{1,128})$`.
    pub fn decode(bytes: &[u8]) -> Option<Identity> {
        let text = std::str::from_utf8(bytes).ok()?;
        let (seat, player) = text.split_once(':')?;
        let digits = seat.as_bytes();
        let well_formed = !digits.is_empty()
            && digits.len() <= 3
            && digits.iter().all(u8::is_ascii_digit)
            && (digits.len() == 1 || digits[0] != b'0');
        let length = player.chars().count();
        if !well_formed || length == 0 || length > 128 {
            return None;
        }
        Some(Identity {
            player: player.to_owned(),
            seat: seat.parse().ok()?,
        })
    }
}

/// A leaf of the group and who it says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leaf {
    pub leaf: u32,
    pub identity: Option<Identity>,
}

fn roster_of(roster: &Roster<'_>) -> Vec<Leaf> {
    roster
        .members_iter()
        .map(|member| Leaf {
            leaf: member.index,
            identity: member
                .signing_identity
                .credential
                .as_basic()
                .and_then(|basic| Identity::decode(basic.identifier())),
        })
        .collect()
}

/// What this design lets a member apply, and commit.
///
///   - A member's commit: removals the external sender proposed, at least one,
///     and nothing else.
///   - A newcomer's external commit: its external init and nothing else.
///
/// When this member commits, it keeps only the service's removals; anything
/// else it may have cached is left out, as ts-mls's member never applies it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rules;

fn from_service(sender: &Sender) -> bool {
    matches!(sender, Sender::External(0))
}

impl MlsRules for Rules {
    type Error = Error;

    fn filter_proposals(
        &self,
        direction: CommitDirection,
        source: CommitSource,
        _roster: &Roster,
        _context: &GroupContext,
        mut proposals: ProposalBundle,
    ) -> Result<ProposalBundle, Error> {
        let newcomer = matches!(source, CommitSource::NewMember(_));
        if direction == CommitDirection::Send {
            if !newcomer {
                proposals.retain(|info| {
                    Ok::<bool, Error>(
                        matches!(info.proposal, BorrowedProposal::Remove(_))
                            && from_service(info.sender()),
                    )
                })?;
            }
            return Ok(proposals);
        }
        let all: Vec<_> = proposals.iter_proposals().collect();
        let allowed = if newcomer {
            all.len() == 1 && matches!(all[0].proposal, BorrowedProposal::ExternalInit(_))
        } else {
            !all.is_empty()
                && all.iter().all(|info| {
                    matches!(info.proposal, BorrowedProposal::Remove(_))
                        && from_service(info.sender())
                })
        };
        if allowed {
            Ok(proposals)
        } else {
            fail("not something this design sends")
        }
    }

    fn commit_options(
        &self,
        _roster: &Roster,
        _context: &GroupContext,
        _proposals: &ProposalBundle,
    ) -> Result<CommitOptions, Error> {
        Ok(CommitOptions::new()
            .with_path_required(true)
            .with_ratchet_tree_extension(true)
            .with_allow_external_commit(true))
    }

    fn encryption_options(
        &self,
        _roster: &Roster,
        _context: &GroupContext,
    ) -> Result<EncryptionOptions, Error> {
        Ok(EncryptionOptions::default())
    }
}

type Config = WithMlsRules<
    Rules,
    WithIdentityProvider<BasicIdentityProvider, WithCryptoProvider<RustCryptoProvider, BaseConfig>>,
>;
type MlsClient = Client<mls_rs::client_builder::IntoConfigOutput<Config>>;
type MlsGroup = Group<mls_rs::client_builder::IntoConfigOutput<Config>>;

fn client(identity: &Identity) -> Result<MlsClient, Error> {
    let crypto = RustCryptoProvider::default();
    let suite = crypto
        .cipher_suite_provider(CIPHERSUITE)
        .ok_or_else(|| Error("no ciphersuite 0x0001".into()))?;
    let (secret, public) = suite
        .signature_key_generate()
        .map_err(|error| Error(format!("signature key: {error:?}")))?;
    let credential = BasicCredential::new(identity.encode()).into_credential();
    Ok(Client::builder()
        .crypto_provider(crypto)
        .identity_provider(BasicIdentityProvider::new())
        .mls_rules(Rules)
        .signing_identity(
            SigningIdentity::new(credential, public),
            secret,
            CIPHERSUITE,
        )
        .build())
}

/// The extension that names the voice service as the group's only external sender.
fn service_extension(service_public_key: &[u8]) -> Result<ExtensionList, Error> {
    let service = SigningIdentity::new(
        BasicCredential::new(SERVICE_NAME.as_bytes().to_vec()).into_credential(),
        service_public_key.to_vec().into(),
    );
    let mut extensions = ExtensionList::new();
    extensions
        .set_from(ExternalSendersExt::new(vec![service]))
        .map_err(|error| Error(format!("extension: {error}")))?;
    Ok(extensions)
}

fn names_only_service(extensions: &ExtensionList, service_public_key: &[u8]) -> bool {
    match extensions.get_as::<ExternalSendersExt>() {
        Ok(Some(senders)) => {
            let named = senders.allowed_senders();
            named.len() == 1 && named[0].signature_key.as_ref() == service_public_key
        }
        _ => false,
    }
}

fn decode(bytes: &[u8]) -> Result<MlsMessage, Error> {
    let mut rest = bytes;
    let message =
        MlsMessage::mls_decode(&mut rest).map_err(|_| Error("not one MLS message".into()))?;
    if !rest.is_empty() {
        return fail("not one MLS message");
    }
    Ok(message)
}

fn encode(message: &MlsMessage) -> Result<Vec<u8>, Error> {
    message
        .mls_encode_to_vec()
        .map_err(|error| Error(format!("encode: {error}")))
}

/// What a received message did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    /// The service proposed removals; `removes` is every leaf now waiting to go.
    Proposal { removes: Vec<u32> },
    /// The group moved to a new epoch.
    Commit { epoch: u64 },
    /// The commit removed this member: it stays at the old epoch for good.
    Removed,
    /// Not something this design sends. Nothing this member applies changed.
    Rejected,
}

/// A candidate for the next epoch: the commit to send, the GroupInfo that
/// follows it, and the member as it will be if the service accepts the commit.
pub struct Candidate {
    pub commit: Vec<u8>,
    pub group_info: Vec<u8>,
    pub member: Member,
}

#[derive(Clone)]
pub struct Member {
    group: MlsGroup,
    service_public_key: Vec<u8>,
    // Leaves the service proposed to remove in this epoch, in the order seen.
    pending: BTreeSet<u32>,
    active: bool,
}

impl Member {
    fn new(group: MlsGroup, service_public_key: &[u8]) -> Member {
        Member {
            group,
            service_public_key: service_public_key.to_vec(),
            pending: BTreeSet::new(),
            active: true,
        }
    }

    fn group_info(group: &MlsGroup) -> Result<Vec<u8>, Error> {
        encode(&group.group_info_message_allowing_ext_commit(true)?)
    }

    /// The first person in voice makes the group and the GroupInfo the next will join from.
    pub fn create(
        identity: &Identity,
        group_id: &[u8],
        service_public_key: &[u8],
    ) -> Result<(Member, Vec<u8>), Error> {
        let group = client(identity)?.create_group_with_id(
            group_id.to_vec(),
            service_extension(service_public_key)?,
            ExtensionList::new(),
            None,
        )?;
        let info = Self::group_info(&group)?;
        Ok((Member::new(group, service_public_key), info))
    }

    /// Join by external commit from the GroupInfo the service holds. The group
    /// must name the service this client talks to as its only external sender.
    pub fn join(
        identity: &Identity,
        group_info: &[u8],
        service_public_key: &[u8],
    ) -> Result<Candidate, Error> {
        let message = decode(group_info)?;
        let client = client(identity)?;
        let info = message
            .as_group_info()
            .ok_or_else(|| Error("not an MLS GroupInfo".into()))?;
        if !names_only_service(&info.group_context().extensions, service_public_key) {
            return fail("the group does not name the voice service as its only external sender");
        }
        let (group, commit) = client.external_commit_builder()?.build(message)?;
        Ok(Candidate {
            commit: encode(&commit)?,
            group_info: Self::group_info(&group)?,
            member: Member::new(group, service_public_key),
        })
    }

    pub fn epoch(&self) -> u64 {
        self.group.current_epoch()
    }

    pub fn group_id(&self) -> &[u8] {
        self.group.group_id()
    }

    /// This member's leaf: the sender in its SFrame key ids.
    pub fn leaf(&self) -> u32 {
        self.group.current_member_index()
    }

    pub fn active(&self) -> bool {
        self.active
    }

    /// Everyone in the group, from this member's own copy of the tree.
    pub fn roster(&self) -> Vec<Leaf> {
        roster_of(&self.group.roster())
    }

    /// The leaves the service has proposed to remove and nobody has committed yet.
    pub fn pending_removals(&self) -> Vec<u32> {
        self.pending.iter().copied().collect()
    }

    /// How many members stand ahead of this one to commit the pending removals.
    pub fn commit_rank(&self) -> Option<usize> {
        let leaf = self.leaf();
        if self.pending.is_empty() || self.pending.contains(&leaf) || !self.active {
            return None;
        }
        Some(
            self.roster()
                .iter()
                .filter(|one| !self.pending.contains(&one.leaf) && one.leaf < leaf)
                .count(),
        )
    }

    /// Apply a message the service passed on. A message this design does not
    /// send, or one that fails mls-rs's checks, changes nothing applied.
    pub fn receive(&mut self, bytes: &[u8]) -> Received {
        self.receive_explained(bytes).0
    }

    /// `receive`, with why a message was rejected.
    pub fn receive_explained(&mut self, bytes: &[u8]) -> (Received, Option<String>) {
        match self.apply(bytes) {
            Ok(received) => (received, None),
            Err(error) => (Received::Rejected, Some(error.0)),
        }
    }

    fn apply(&mut self, bytes: &[u8]) -> Result<Received, Error> {
        if !self.active {
            return fail("this member was removed");
        }
        let message = decode(bytes)?;
        if message.wire_format() != mls_rs::WireFormat::PublicMessage {
            return fail("not a public message");
        }
        // Applied to a copy, so that a message refused after mls-rs took it in
        // (a proposal of another kind, a group that names another sender)
        // leaves this member as it was.
        let mut next = self.group.clone();
        let received = next.process_incoming_message(message)?;
        if !names_only_service(&next.context().extensions, &self.service_public_key) {
            return fail("the group would name another external sender");
        }
        match received {
            ReceivedMessage::Proposal(description) => {
                let Proposal::Remove(remove) = &description.proposal else {
                    return fail("a proposal other than a removal");
                };
                if !matches!(
                    description.sender,
                    mls_rs::group::ProposalSender::External(0)
                ) {
                    return fail("a proposal not from the voice service");
                }
                self.group = next;
                self.pending.insert(remove.to_remove());
                Ok(Received::Proposal {
                    removes: self.pending_removals(),
                })
            }
            ReceivedMessage::Commit(description) => match description.effect {
                CommitEffect::Removed { .. } => {
                    self.group = next;
                    self.pending.clear();
                    self.active = false;
                    Ok(Received::Removed)
                }
                CommitEffect::NewEpoch(_) => {
                    self.group = next;
                    self.pending.clear();
                    Ok(Received::Commit {
                        epoch: self.epoch(),
                    })
                }
                CommitEffect::ReInit(_) => fail("a reinit"),
            },
            _ => fail("not a proposal or a commit"),
        }
    }

    /// Commit the removals the service proposed. This member is unchanged: it
    /// moves to `candidate.member` only once the service has accepted it.
    pub fn commit(&self) -> Result<Candidate, Error> {
        if self.commit_rank().is_none() {
            return fail("nothing for this member to commit");
        }
        let mut next = self.group.clone();
        let output = next.commit_builder().build()?;
        let group_info = output
            .external_commit_group_info
            .as_ref()
            .ok_or_else(|| Error("no GroupInfo with the commit".into()))?;
        let commit = encode(&output.commit_message)?;
        let group_info = encode(group_info)?;
        next.apply_pending_commit()?;
        let mut member = Member::new(next, &self.service_public_key);
        member.active = true;
        Ok(Candidate {
            commit,
            group_info,
            member,
        })
    }

    /// This epoch's SFrame base key (RFC 9605 section 5.2).
    pub fn base_key(&self) -> Result<Vec<u8>, Error> {
        Ok(self
            .group
            .export_secret(BASE_KEY_LABEL, &[], KEY_BYTES)?
            .as_bytes()
            .to_vec())
    }

    /// What every member of this epoch holds and nobody outside it does: the
    /// table voice code is made from it.
    pub fn authenticator(&self) -> Result<Vec<u8>, Error> {
        Ok(self.group.epoch_authenticator()?.as_bytes().to_vec())
    }
}
