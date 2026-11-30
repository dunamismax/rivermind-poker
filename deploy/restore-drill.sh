#!/usr/bin/env bash
# The restore drill for rivermindpoker.com's database (P7.2): put a backup of
# rivermind_poker onto a scratch database on the host's cluster, check that it
# is the site's data whole, have the release read it, and drop it again.
#
#   sudo bash deploy/restore-drill.sh            the dump in the latest off-site
#                                                snapshot (ubuntu-vm-backup's restic
#                                                repository in B2), fetched now
#   sudo bash deploy/restore-drill.sh FILE       a dump on disk, such as a deploy's
#                                                /var/backups/rivermindpoker.com/pre-migrate-*.dump
#
# The nightly backups themselves are ubuntu-vm-backup's (docs/BACKUPS.md there):
# its 07:30 UTC job dumps every database with `pg_dump --format=custom --create`,
# uploads the dumps to restic, and restores each into a throwaway cluster and
# reads every table before it publishes. This drill is the site's own check on
# top of that: the restored ledger balances, every migration is there, and the
# serving release's own code reads the restored database.
#
# It runs as root on ubuntu-vm, inside with-deploy-lock (it takes the lock
# itself), and touches nothing but the scratch database it makes and drops. It
# prints counts, never a player, a handle or an address.
set -euo pipefail

DB=rivermind_poker
SCRATCH=rivermind_poker_restore_drill
SITE=rivermindpoker.com
RELEASE=/srv/$SITE/current
NODE=/opt/node-26/bin/node
BACKUP_REPO=/home/sawyer/github/ubuntu-vm-backup
# Where ubuntu-vm-backup stages the off-site tree; restic snapshots hold it at this path.
OFFSITE_DIR=/var/tmp/ubuntu-vm-backup-offsite
OFFSITE_PATH=data/postgresql/$DB.dump

say() { printf '%s\n' "$*"; }
die() { printf 'restore-drill: %s\n' "$*" >&2; exit 1; }

[[ $EUID -eq 0 ]] || die "run as root on ubuntu-vm"
if [[ -z ${RIVERMIND_DRILL_LOCKED:-} ]]; then
    RIVERMIND_DRILL_LOCKED=1 exec /usr/local/sbin/with-deploy-lock \
        env RIVERMIND_DRILL_LOCKED=1 bash "$(readlink -f "$0")" "$@"
fi

work=$(mktemp -d /var/tmp/rivermind-restore-drill.XXXXXX)
chmod 0700 "$work"
psql_scratch() { runuser -u postgres -- psql -X -v ON_ERROR_STOP=1 -d "$SCRATCH" -Atc "$1"; }
psql_live() { runuser -u postgres -- psql -X -v ON_ERROR_STOP=1 -d "$DB" -Atc "$1"; }
cleanup() {
    runuser -u postgres -- dropdb --if-exists "$SCRATCH" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

started=$(date +%s)
dump=$work/$DB.dump
if [[ $# -ge 1 ]]; then
    [[ -f $1 ]] || die "no dump at $1"
    cp -- "$1" "$dump"
    say "source: $1"
else
    # ubuntu-vm-backup's helpers read its restic settings and its manifest.
    # shellcheck disable=SC2034 # lib.sh reads it
    repo=$BACKUP_REPO
    # shellcheck source=/dev/null
    source "$BACKUP_REPO/bin/lib.sh"
    load_restic_env
    snapshot=$(offsite_snapshot)
    manifest=$BACKUP_REPO/inventory/offsite.tsv
    uvb_restic dump --quiet "$snapshot" "$OFFSITE_DIR/$OFFSITE_PATH" > "$dump" ||
        die "restic could not dump $OFFSITE_PATH from snapshot $snapshot"
    want=$(awk -F'\t' -v path="$OFFSITE_PATH" '$1 == path {print $3}' "$manifest")
    got=$(sha256sum "$dump" | cut -d' ' -f1)
    [[ -n $want && $got == "$want" ]] || die "the fetched dump does not match the manifest's SHA-256"
    taken=$(awk '$1 == "#" && $2 == "snapshot" {print $4; exit}' "$manifest")
    say "source: off-site snapshot ${snapshot:0:12} of $taken, $OFFSITE_PATH (SHA-256 matches the manifest)"
fi
say "dump: $(stat -c %s "$dump") bytes"

# A fresh scratch database, restored with constraints, indexes and keys as
# dumped. The dump stays root's: pg_restore reads it on its standard input.
runuser -u postgres -- dropdb --if-exists "$SCRATCH" 2>/dev/null
runuser -u postgres -- createdb --template=template0 "$SCRATCH"
restore_started=$(date +%s.%N)
runuser -u postgres -- pg_restore --exit-on-error --no-owner --no-acl --dbname="$SCRATCH" < "$dump" ||
    die "pg_restore failed"
restore_took=$(python3 -c "import sys; print(f'{float(sys.argv[2]) - float(sys.argv[1]):.1f}')" \
    "$restore_started" "$(date +%s.%N)")
say "restored into $SCRATCH in $restore_took s"

# Every migration the release knows is recorded, in the release's order.
applied=$(psql_scratch 'SELECT count(*) FROM drizzle.__drizzle_migrations')
expected=$(python3 -c 'import json, sys; print(len(json.load(open(sys.argv[1]))["entries"]))' \
    "$RELEASE/drizzle/meta/_journal.json")
say "migrations: $applied recorded, the serving release has $expected"
[[ $applied -ge 1 && $applied -le $expected ]] || die "the restored database's migrations do not fit the release"

# Each table's rows, beside the live database's now (the live one has moved on since the dump).
say "rows (restored / live now):"
while IFS= read -r table; do
    printf '  %-20s %8s / %s\n' "$table" "$(psql_scratch "SELECT count(*) FROM app.\"$table\"")" \
        "$(psql_live "SELECT count(*) FROM app.\"$table\"")"
done < <(psql_scratch "SELECT tablename FROM pg_tables WHERE schemaname = 'app' ORDER BY tablename")

# The ledger balances: every player's entries add up to their balance, and the
# last entry's balance_after is that balance (schema.ts, ledger_entries).
unbalanced=$(psql_scratch "
    SELECT count(*) FROM app.players p
    LEFT JOIN (SELECT player_id, sum(amount) AS total FROM app.ledger_entries GROUP BY player_id) l
        ON l.player_id = p.id
    WHERE coalesce(l.total, 0) <> p.balance")
last_off=$(psql_scratch "
    SELECT count(*) FROM app.players p
    JOIN LATERAL (SELECT balance_after FROM app.ledger_entries e WHERE e.player_id = p.id
                  ORDER BY e.id DESC LIMIT 1) last ON true
    WHERE last.balance_after <> p.balance")
chips=$(psql_scratch 'SELECT coalesce(sum(balance), 0) FROM app.players')
seated=$(psql_scratch 'SELECT coalesce(sum(stack), 0) FROM app.seats')
say "ledger: $unbalanced players whose entries do not add up to their balance, $last_off whose last entry disagrees"
say "chips: $chips in wallets, $seated on seats"
[[ $unbalanced == 0 && $last_off == 0 ]] || die "the restored ledger does not balance"

# The serving release reads the restored database through its own code: the
# owner's moderation commands list the reports and the speaking suspensions.
url="postgresql:///$SCRATCH?host=/var/run/postgresql&options=-c%20search_path%3Dapp"
for command in reports suspensions; do
    lines=$(cd /tmp && runuser -u postgres -- env DATABASE_URL="$url" \
        "$NODE" "$RELEASE/build/moderation.js" "$command" | wc -l) ||
        die "the release could not read the restored database ($command)"
    say "release $(head -c 12 "$RELEASE/REVISION") moderation $command: read, $lines lines"
done

say "restore drill passed in $(( $(date +%s) - started )) s; $SCRATCH dropped"
