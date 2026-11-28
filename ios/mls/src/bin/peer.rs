// A driver for the interop check (`web/scripts/mls-native.ts`): it holds named
// mls-rs members and answers one command a line on stdin, so that Node can
// put them in one group with ts-mls members and the voice service's delivery
// rules. Fields are tab-separated; bytes are hex.
//
//   create NAME IDENTITY GROUP_ID SERVICE_KEY   -> ok GROUP_INFO
//   join NAME IDENTITY GROUP_INFO SERVICE_KEY   -> ok COMMIT GROUP_INFO   (a candidate)
//   commit NAME                                 -> ok COMMIT GROUP_INFO   (a candidate)
//   accept NAME | drop NAME                     -> ok                     (the candidate)
//   receive NAME MESSAGE                        -> ok proposal LEAVES | ok commit EPOCH | ok removed | ok rejected
//   state NAME                                  -> ok EPOCH LEAF ACTIVE AUTHENTICATOR BASE_KEY ROSTER PENDING RANK
//
// A failure answers `err MESSAGE`. ROSTER is `leaf=seat:player` joined by `;`
// with the identity in hex; PENDING is leaves joined by `,`; RANK is `-` for none.
use std::collections::HashMap;
use std::io::{self, BufRead, Write};

use rivermind_mls::{Candidate, Error, Identity, Member, Received};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, Error> {
    if text.len() % 2 != 0 {
        return Err(Error("odd hex".into()));
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).map_err(|_| Error("bad hex".into())))
        .collect()
}

fn identity(text: &str) -> Result<Identity, Error> {
    Identity::decode(&unhex(text)?).ok_or_else(|| Error("bad identity".into()))
}

struct Peer {
    members: HashMap<String, Member>,
    candidates: HashMap<String, Candidate>,
}

impl Peer {
    fn member(&mut self, name: &str) -> Result<&mut Member, Error> {
        self.members
            .get_mut(name)
            .ok_or_else(|| Error(format!("no member {name}")))
    }

    fn run(&mut self, fields: &[&str]) -> Result<String, Error> {
        match fields {
            ["create", name, who, group_id, service] => {
                let (member, info) =
                    Member::create(&identity(who)?, &unhex(group_id)?, &unhex(service)?)?;
                self.members.insert((*name).into(), member);
                Ok(hex(&info))
            }
            ["join", name, who, info, service] => {
                let candidate = Member::join(&identity(who)?, &unhex(info)?, &unhex(service)?)?;
                let answer = format!("{}\t{}", hex(&candidate.commit), hex(&candidate.group_info));
                self.candidates.insert((*name).into(), candidate);
                Ok(answer)
            }
            ["commit", name] => {
                let candidate = self.member(name)?.commit()?;
                let answer = format!("{}\t{}", hex(&candidate.commit), hex(&candidate.group_info));
                self.candidates.insert((*name).into(), candidate);
                Ok(answer)
            }
            ["accept", name] => {
                let candidate = self
                    .candidates
                    .remove(*name)
                    .ok_or_else(|| Error(format!("no candidate {name}")))?;
                self.members.insert((*name).into(), candidate.member);
                Ok(String::new())
            }
            ["drop", name] => {
                self.candidates.remove(*name);
                Ok(String::new())
            }
            ["receive", name, message] => {
                let bytes = unhex(message)?;
                let (received, why) = self.member(name)?.receive_explained(&bytes);
                if let (Some(why), Ok(_)) = (why, std::env::var("RIVERMIND_MLS_DEBUG")) {
                    eprintln!("{name} rejected: {why}");
                }
                Ok(match received {
                    Received::Proposal { removes } => format!(
                        "proposal\t{}",
                        removes
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                    Received::Commit { epoch } => format!("commit\t{epoch}"),
                    Received::Removed => "removed".into(),
                    Received::Rejected => "rejected".into(),
                })
            }
            ["state", name] => {
                let member = self.member(name)?;
                let roster = member
                    .roster()
                    .iter()
                    .map(|one| {
                        let who = one
                            .identity
                            .as_ref()
                            .map(|i| hex(&i.encode()))
                            .unwrap_or_default();
                        format!("{}={who}", one.leaf)
                    })
                    .collect::<Vec<_>>()
                    .join(";");
                let pending = member
                    .pending_removals()
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let rank = member
                    .commit_rank()
                    .map(|r| r.to_string())
                    .unwrap_or_else(|| "-".into());
                Ok(format!(
                    "{}\t{}\t{}\t{}\t{}\t{roster}\t{pending}\t{rank}",
                    member.epoch(),
                    member.leaf(),
                    member.active(),
                    hex(&member.authenticator()?),
                    hex(&member.base_key()?),
                ))
            }
            _ => Err(Error(format!("unknown command {:?}", fields.first()))),
        }
    }
}

fn main() {
    let mut peer = Peer {
        members: HashMap::new(),
        candidates: HashMap::new(),
    };
    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let fields: Vec<&str> = line.split('\t').collect();
        let answer = match peer.run(&fields) {
            Ok(text) if text.is_empty() => "ok".to_owned(),
            Ok(text) => format!("ok\t{text}"),
            Err(error) => format!("err\t{}", error.0.replace(['\t', '\n'], " ")),
        };
        if writeln!(out, "{answer}")
            .and_then(|()| out.flush())
            .is_err()
        {
            break;
        }
    }
}
