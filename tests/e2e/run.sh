#!/bin/sh
# End to end checks of a built server with real clients:
#   - rmapi (github.com/ddvk/rmapi), the sync 1.5 client many tools build on
#   - the embedded web ui in headless Chrome (needs python playwright)
#
#   tests/e2e/run.sh path/to/rmapi [server binary]
#
# E2E_PORT (3931) moves the server to another port when that one is taken; Paprika's stand-in takes the next one
# and the MQTT broker E2E_PORT + 15000. On Windows it runs in Git Bash.
set -eu
RMAPI=${1:?usage: run.sh <rmapi binary> [server binary]}
BIN=${2:-target/release/rmfakecloud}
HERE=$(cd "$(dirname "$0")" && pwd)
WORK=$(mktemp -d)
# waits for the server to end before its data folder goes: Windows keeps an open database file
trap 'kill $PID $FAKE 2>/dev/null || true; wait 2>/dev/null || true; rm -rf "$WORK"' EXIT
PORT=${E2E_PORT:-3931}
MQTT_PORT=$((PORT + 15000))
FAKE_PORT=$((PORT + 1))
PID='' FAKE=''
URL=http://localhost:$PORT
export JWT_SECRET_KEY=e2e-only-key-of-at-least-thirty-two-bytes LISTEN_ADDRESS=127.0.0.1 DATADIR="$WORK/data" PORT MQTT_PORT STORAGE_URL="$URL"
# another server on the port would answer the checks in place of this one
curl -fs -m 2 "$URL/health" >/dev/null 2>&1 && { echo "FAIL: port $PORT is taken; set E2E_PORT to a free one"; exit 1; }
# a Dropbox app that does not exist: the sign-in round trip is checked up to the provider
export RM_DROPBOX_APP_KEY=e2e-dropbox-key RM_DROPBOX_APP_SECRET=CHANGE_ME
# a Paprika of our own, for the Paprika integration's page (ui.py)
if command -v python3 >/dev/null; then
    python3 "$HERE/fake_paprika.py" "$FAKE_PORT" &
    FAKE=$!
    export RM_PAPRIKA_API=http://127.0.0.1:$FAKE_PORT/api
fi
"$BIN" >"$WORK/server.log" 2>&1 &
PID=$!
i=0
until curl -fs -m 2 "$URL/health" >/dev/null 2>&1; do
    i=$((i + 1)); [ $i -lt 50 ] || { cat "$WORK/server.log"; exit 1; }
    sleep 0.2
done
fail() { echo "FAIL: $*"; tail -20 "$WORK/server.log"; exit 1; }
say() { echo "ok   $*"; }

# the first login on an empty data directory creates the admin; the sign-in page asks for it until then
curl -fs "$URL/ui/api/setup" | grep -q '"needs_account":true' || fail "an empty server asks for the first account"
# only with the setup code the server wrote to its log
SETUP=$(sed -n 's/.*with the setup code \([A-Z0-9-]*\).*/\1/p' "$WORK/server.log" | head -n 1)
[ -n "$SETUP" ] || fail "the log holds the setup code"
curl -fs -o /dev/null -X POST "$URL/ui/api/login" -H 'content-type: application/json' -d '{"email":"test","password":"testpass"}' && fail "no first account without the setup code"
curl -fs -o /dev/null -X POST "$URL/ui/api/login" -H 'content-type: application/json' -d '{"email":"test","password":"testpass","setup_code":"AAAA-BBBB-CCCC"}' && fail "no first account with a wrong setup code"
curl -fs -o /dev/null -X POST "$URL/ui/api/login" -H 'content-type: application/json' -d '{"email":"test","password":"testpass","address":"not an address","setup_code":"'"$SETUP"'"}' && fail "an invalid email address makes no account"
TOK=$(curl -fs -X POST "$URL/ui/api/login" -H 'content-type: application/json' -d '{"email":"test","password":"testpass","address":"test@example.com","setup_code":"'"$SETUP"'"}') || fail "first login"
say "first login with the setup code creates the admin account"
curl -fs "$URL/ui/api/setup" | grep -q '"needs_account":false' || fail "with an account the page signs in"
curl -fs -o /dev/null -X POST "$URL/ui/api/login" -H 'content-type: application/json' -d '{"email":"te st","password":"testpass"}' || fail "the account name as typed, with a space, signs in"
AUTH="Authorization: Bearer $TOK"
curl -fs -H "$AUTH" "$URL/ui/api/users" | grep -q '"email":"test@example.com"' || fail "the first account keeps the email address it was created with"
CODE=$(curl -fs "$URL/ui/api/newcode" -H "$AUTH" | tr -d '"')

export RMAPI_HOST="$URL" RMAPI_CONFIG="$WORK/rmapi.conf"
cd "$WORK"
printf '%%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>endobj\ntrailer<</Root 1 0 R>>\n%%%%EOF\n' >paper.pdf
# Git Bash rewrites an argument that starts with / into a Windows path (/Books becomes C:/Program Files/Git/Books);
# rmapi's arguments are paths in the cloud, which must stay as they are
r() { MSYS_NO_PATHCONV=1 timeout 60 "$RMAPI" "$@" 2>&1; }

echo "$CODE" | r ls >/dev/null || fail "rmapi pairing"
say "rmapi pairs with a one-time code"
r mkdir /Books >/dev/null || fail "rmapi mkdir"
r put paper.pdf /Books | grep -q OK || fail "rmapi put"
r ls /Books | grep -q "paper" || fail "rmapi ls after put"
say "rmapi creates a folder and uploads into it"
r mv /Books/paper /Books/renamed >/dev/null || fail "rmapi mv"
r ls /Books | grep -q "renamed" || fail "rmapi ls after mv"
say "rmapi renames"

TREE=$(curl -fs "$URL/ui/api/documents" -H "$AUTH")
echo "$TREE" | grep -q '"name":"Books"' || fail "ui tree misses the folder"
ID=$(echo "$TREE" | grep -oE '"children":\[\{"id":"[^"]+' | cut -d'"' -f6)
say "the web ui sees what rmapi synced"
curl -fs -o /dev/null -X PUT "$URL/ui/api/documents" -H "$AUTH" -H 'content-type: application/json' -d "{\"documentId\":\"$ID\",\"name\":\"from-ui\",\"parentId\":\"\"}" || fail "ui rename"
curl -fs -o /dev/null -X POST "$URL/ui/api/documents/upload" -H "$AUTH" -F parent=root -F "file=@paper.pdf;filename=paper.pdf;type=application/pdf" || fail "ui upload"
LS=$(r ls /)
echo "$LS" | grep -q "from-ui" || fail "rmapi does not see the ui rename"
echo "$LS" | grep -q "paper" || fail "rmapi does not see the ui upload"
say "rmapi sees ui rename, move and upload"
r get /from-ui >/dev/null || fail "rmapi get"
# the archive's PDF read with python, which the run needs anyway; Git Bash has no unzip
python3 -c 'import sys, zipfile; z = zipfile.ZipFile(sys.argv[1]); sys.exit(0 if any(n.endswith(".pdf") and z.read(n) == open(sys.argv[2], "rb").read() for n in z.namelist()) else 1)' from-ui.rmdoc paper.pdf || fail "downloaded payload differs"
say "rmapi downloads the document, payload intact"
r rm /from-ui >/dev/null || fail "rmapi rm"
r ls / | grep -q "from-ui" && fail "document still listed after rm"
# ddvk/rmapi deletes for good, rmapi-rs moves to the trash: empty it, so the web ui's checks start from one state
curl -fs -o /dev/null -X POST "$URL/ui/api/trash/empty" -H "$AUTH" || fail "empty the trash"
say "rmapi deletes"
grep -qiE 'level=error|panicked' "$WORK/server.log" && fail "server logged errors"
say "server log is clean"

python3 "$HERE/features.py" "$URL" || fail "features"

# screenshare signaling, with the MQTT client library of this folder's own package (package.json, pnpm-lock.yaml)
command -v node >/dev/null || fail "mqtt signaling: node is not installed"
command -v pnpm >/dev/null || fail "mqtt signaling: pnpm is not installed"
(cd "$HERE" && pnpm install --frozen-lockfile --silent) || fail "mqtt signaling: pnpm install in tests/e2e"
CODE=$(curl -fs "$URL/ui/api/newcode" -H "$AUTH" | tr -d '"')
DEV=$(curl -fs -X POST "$URL/token/json/2/device/new" -d "{\"code\":\"$CODE\",\"deviceDesc\":\"remarkable\",\"deviceID\":\"tab1\"}")
USR=$(curl -fs -X POST "$URL/token/json/2/user/new" -H "Authorization: Bearer $DEV")
WS_URL="ws://localhost:$PORT/mqtt" TCP_URL="mqtt://localhost:$MQTT_PORT" WEB_TOKEN="$TOK" USER_TOKEN="$USR" USER_ID=test \
    node "$HERE/mqtt.cjs" || fail "mqtt signaling"

if python3 -c 'import playwright' 2>/dev/null; then
    python3 "$HERE/ui.py" "$URL" "${SHOTS:-}" || fail "web ui"
    # the browser checks end by renaming the account; rmapi was paired under the old name
    r ls / | grep -q "renamed in the browser" || fail "rmapi lost its pairing when the account was renamed"
    r mkdir /AfterRename >/dev/null || fail "rmapi can not write after the account was renamed"
    say "a paired client keeps working after its account is renamed"
else
    echo "skip web ui checks (python playwright not installed)"
fi
echo "end to end: all good"
