#!/usr/bin/env python3
"""Checks the features added on top of the original server, over the http api, as two users.

    features.py http://localhost:3931

Expects the admin `test` / `testpass` to exist. Standard library only.
"""
import gzip, http.client, io, json, os, sys, threading, time, urllib.parse, zipfile

base = urllib.parse.urlparse(sys.argv[1])
problems = []
PDF = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>endobj\ntrailer<</Root 1 0 R>>\n%%EOF\n"


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what)
    if not cond:
        problems.append(what)


def call(method, path, token=None, body=None, headers=None):
    c = http.client.HTTPConnection(base.hostname, base.port, timeout=30)
    h = dict(headers or {})
    if token:
        h["Authorization"] = "Bearer " + token
    if isinstance(body, (dict, list)):
        body = json.dumps(body)
        h["Content-Type"] = "application/json"
    c.request(method, path, body=body, headers=h)
    r = c.getresponse()
    data = r.read()
    c.close()
    try:
        parsed = json.loads(data)
    except ValueError:
        parsed = data
    return r.status, parsed, {k.lower(): v for k, v in r.getheaders()}


def login(user, pw):
    st, _, _ = call("POST", "/ui/api/login", body={"email": user, "password": pw})
    c = http.client.HTTPConnection(base.hostname, base.port, timeout=30)
    c.request("POST", "/ui/api/login", body=json.dumps({"email": user, "password": pw}), headers={"Content-Type": "application/json"})
    r = c.getresponse()
    tok = r.read().decode()
    c.close()
    return tok if r.status == 200 else None


def upload(token, name, data=PDF, parent="root"):
    b = "----feat"
    body = ("--%s\r\nContent-Disposition: form-data; name=\"parent\"\r\n\r\n%s\r\n--%s\r\nContent-Disposition: form-data; name=\"file\"; filename=\"%s\"\r\nContent-Type: application/pdf\r\n\r\n" % (b, parent, b, name)).encode() + data + ("\r\n--%s--\r\n" % b).encode()
    st, docs, _ = call("POST", "/ui/api/documents/upload", token, body, {"Content-Type": "multipart/form-data; boundary=" + b})
    return docs[0]["ID"] if st == 200 else None


def names(tree, key="Entries"):
    out = {}

    def walk(entries, path):
        for e in entries or []:
            out[e["id"]] = path + e["name"]
            if e.get("isFolder"):
                walk(e.get("children"), path + e["name"] + "/")

    walk(tree[key], "")
    return out


admin = login("test", "testpass")
check(bool(admin), "admin signs in")

# ---- a second user, and the admin role switch
st, _, _ = call("POST", "/ui/api/users", admin, {"userid": "friend", "email": "friend@example.com", "newpassword": "friendpass"})
check(st in (201, 400), "second user exists")
friend = login("friend", "friendpass")
check(bool(friend), "second user signs in")
check(call("GET", "/ui/api/users", friend)[0] == 403, "a normal user can not list users")
check(call("PUT", "/ui/api/users", admin, {"userid": "friend", "isAdmin": True})[0] == 202, "admin role is granted")
check(call("GET", "/ui/api/users", login("friend", "friendpass"))[0] == 200, "the new admin can list users after signing in again")
check(call("PUT", "/ui/api/users", admin, {"userid": "friend", "isAdmin": False})[0] == 202, "admin role is removed")
check(call("PUT", "/ui/api/users", admin, {"userid": "test", "isAdmin": False})[0] == 400, "an admin can not demote themselves")
friend = login("friend", "friendpass")

# ---- live events: listen while things happen
events = []


def listen():
    # longer than the stream's keep-alive (20 seconds), so a slow stretch between events does not end the listening
    c = http.client.HTTPConnection(base.hostname, base.port, timeout=60)
    c.request("GET", "/ui/api/events/stream", headers={"Authorization": "Bearer " + admin, "Accept": "text/event-stream"})
    r = c.getresponse()
    events.append(("content-type", r.getheader("content-type")))
    try:
        while True:
            line = r.fp.readline()
            if not line:
                break
            if line.startswith(b"data:"):
                events.append(json.loads(line[5:]))
    except Exception:
        pass


threading.Thread(target=listen, daemon=True).start()
time.sleep(0.5)

# ---- rename, move
doc = upload(admin, "Report.pdf")
check(bool(doc), "upload")
st, folder, _ = call("POST", "/ui/api/folders", admin, {"name": "Work", "parentId": ""})
st, sub, _ = call("POST", "/ui/api/folders", admin, {"name": "Inner", "parentId": folder["ID"]})
check(call("PATCH", "/ui/api/documents/" + doc, admin, {"name": "Annual Report"})[0] == 200, "rename")
check(call("PATCH", "/ui/api/documents/%s/parent" % doc, admin, {"parent": sub["ID"]})[0] == 200, "move into a subfolder")
tree = call("GET", "/ui/api/documents", admin)[1]
check(names(tree).get(doc) == "Work/Inner/Annual Report", "the tree shows the new name and place: %s" % names(tree).get(doc))
check(call("PATCH", "/ui/api/documents/%s/parent" % folder["ID"], admin, {"parent": sub["ID"]})[0] == 400, "a folder can not be moved into its own subfolder")
check(call("PATCH", "/ui/api/documents/%s/parent" % doc, admin, {"parent": "no-such-folder"})[0] == 400, "moving into a missing folder is refused")
check(call("PATCH", "/ui/api/documents/" + doc, admin, {"name": "  "})[0] == 400, "an empty name is refused")
check(call("PATCH", "/ui/api/documents/nope", admin, {"name": "x"})[0] == 404, "renaming an unknown document is 404")
check(call("PATCH", "/ui/api/documents/" + doc, friend, {"name": "hijack"})[0] == 404, "another user can not rename it")

# ---- archive and restore
check(call("POST", "/ui/api/documents/%s/archive" % folder["ID"], admin)[0] == 400, "folders are not archived")
check(call("POST", "/ui/api/documents/%s/archive" % doc, admin)[0] == 200, "archive")
tree = call("GET", "/ui/api/documents", admin)[1]
check(doc not in names(tree), "an archived document leaves the synced account")
arch = call("GET", "/ui/api/archive", admin)[1]
check(len(arch) == 1 and arch[0]["name"] == "Annual Report" and arch[0]["type"] == "pdf", "it is listed in the archive")
check(call("GET", "/ui/api/archive", friend)[1] == [], "the archive is per user")
check(call("POST", "/ui/api/archive/%s/restore" % doc, friend)[0] == 400, "another user can not restore it")
check(call("POST", "/ui/api/archive/%s/restore" % doc, admin)[0] == 200, "restore")
tree = call("GET", "/ui/api/documents", admin)[1]
check(names(tree).get(doc) == "Work/Inner/Annual Report", "restored where it was")
check(call("GET", "/ui/api/archive", admin)[1] == [], "the archive is empty again")
st, data, _ = call("GET", "/ui/api/documents/" + doc, admin)
check(st == 200 and data == PDF, "the restored document has its content")
doc2 = upload(admin, "Old.pdf")
call("POST", "/ui/api/documents/%s/archive" % doc2, admin)
check(call("DELETE", "/ui/api/archive/" + doc2, admin)[0] == 200 and call("GET", "/ui/api/archive", admin)[1] == [], "an archived document can be deleted for good")
doc3 = upload(admin, "Spare.pdf")
call("POST", "/ui/api/documents/%s/archive" % doc3, admin)
check(call("POST", "/ui/api/archive/%s/trash" % doc3, friend)[0] == 400, "another user can not move it to the trash")
check(call("POST", "/ui/api/archive/%s/trash" % doc3, admin)[0] == 200 and call("GET", "/ui/api/archive", admin)[1] == [], "an archived document moves to the trash")
trashed = [e for e in call("GET", "/ui/api/documents", admin)[1].get("Trash", []) if e["id"] == doc3]
check(len(trashed) == 1, "it waits in the trash: %s" % trashed)
check(call("POST", "/ui/api/archive/%s/trash" % doc3, admin)[0] == 400, "the archive's copy is used up")
check(call("DELETE", "/ui/api/documents/" + doc3, admin)[0] == 200, "and from the trash it can be deleted for good")

# ---- sharing
check(call("GET", "/ui/api/sharetargets", admin)[1] == ["friend"], "share targets are the other users")
check(call("POST", "/ui/api/documents/%s/share" % doc, admin, {"userid": "friend"})[0] == 200, "share")
check(call("POST", "/ui/api/documents/%s/share" % doc, admin, {"userid": "test"})[0] == 400, "sharing with yourself is refused")
check(call("POST", "/ui/api/documents/%s/share" % doc, admin, {"userid": "nobody"})[0] == 400, "sharing with an unknown user is refused")
check(call("POST", "/ui/api/documents/%s/share" % doc, friend, {"userid": "test"})[0] == 403, "an account that is not an administrator does not share")
check(call("GET", "/ui/api/sharetargets", friend)[1] == [], "an account that is not an administrator sees no account names")
theirs = call("GET", "/ui/api/documents", friend)[1]
got = [i for i, n in names(theirs).items() if n == "Annual Report"]
check(len(got) == 1 and got[0] != doc, "the other user has their own copy at the top level")
st, data, _ = call("GET", "/ui/api/documents/" + got[0], friend)
check(st == 200 and data == PDF, "the copy has the content")
call("DELETE", "/ui/api/documents/" + got[0], friend)
check(doc in names(call("GET", "/ui/api/documents", admin)[1]), "deleting the copy leaves the original")
sh = call("GET", "/ui/api/shares", friend)[1]
check(len(sh) == 1 and sh[0]["from"] == "test" and sh[0]["to"] == "friend", "both sides see the share in their history")

# ---- devices
code = call("GET", "/ui/api/newcode", admin)[1]
st, dev, _ = call("POST", "/token/json/2/device/new", body={"code": code, "deviceDesc": "remarkable", "deviceID": "tablet-1"})
dev = dev.decode()
st, utok, _ = call("POST", "/token/json/2/user/new", dev)
check(st == 200, "a paired device gets a user token")
# sharing by email without email set up: a clear refusal, so the tablet stops retrying, and a line in the history
b = "----mail"
mail = "".join("--%s\r\nContent-Disposition: form-data; name=\"%s\"\r\n\r\n%s\r\n" % (b, k, v) for k, v in (("to", "a@example.com"), ("subject", "Notes"), ("html", "hi"))).encode()
mail += ("--%s\r\nContent-Disposition: form-data; name=\"attachment\"; filename=\"Notes.pdf\"\r\nContent-Type: application/pdf\r\n\r\n" % b).encode() + PDF + ("\r\n--%s--\r\n" % b).encode()
st, _, _ = call("POST", "/api/v2/document", utok.decode(), mail, {"Content-Type": "multipart/form-data; boundary=" + b})
check(st == 400, "an email without email set up is refused, not failed (%s)" % st)
devs = call("GET", "/ui/api/devices", admin)[1]
mine = [d for d in devs if d["id"] == "tablet-1"]
check(len(mine) == 1 and mine[0]["pairedAt"] and mine[0]["description"] == "remarkable", "the device is listed")
check(call("GET", "/ui/api/devices", friend)[1] == [], "devices are per user")
check(call("DELETE", "/ui/api/devices/tablet-1", admin)[0] == 200, "unpair from the web")
check(call("POST", "/token/json/2/user/new", dev)[0] == 401, "the unpaired device's token no longer works")
check(all(d["id"] != "tablet-1" for d in call("GET", "/ui/api/devices", admin)[1]), "the device is gone from the list")

# ---- history, log, compression
time.sleep(0.5)
kinds = [e["kind"] for e in events if isinstance(e, dict)]
check(events and events[0] == ("content-type", "text/event-stream"), "the event stream is server-sent events")
for k in ("doc.uploaded", "folder.created", "doc.changed", "doc.archived", "doc.restored", "doc.shared", "device.paired", "device.unpaired"):
    check(k in kinds, "live event %s arrived" % k)
check("doc.received" not in kinds, "events of other users are not delivered")
hist = call("GET", "/ui/api/events", admin)[1]
check(hist[0]["kind"] == "device.unpaired" and any(e["kind"] == "doc.shared" and e["data"]["to"] == "friend" for e in hist), "the activity history is stored, newest first")
check(any(e["kind"] == "doc.received" for e in call("GET", "/ui/api/events", friend)[1]), "the receiver has the share in their history")
mails = call("GET", "/ui/api/emails", admin)[1]
check(len(mails) == 1 and not mails[0]["ok"] and mails[0]["to"] == ["a@example.com"] and mails[0]["attachments"] == ["Notes.pdf"] and "not set up" in mails[0]["error"], "the refused email is in the history with the reason")
st, log, _ = call("GET", "/ui/api/admin/logs", admin)
check(st == 200 and any("level=" in l for l in log), "admins can read the server log")
check(call("GET", "/ui/api/admin/logs", friend)[0] == 403, "normal users can not")
c = http.client.HTTPConnection(base.hostname, base.port, timeout=30)
c.request("GET", "/ui/api/events", headers={"Authorization": "Bearer " + admin, "Accept-Encoding": "gzip"})
r = c.getresponse()
raw = r.read()
check(r.getheader("content-encoding") == "gzip" and json.loads(gzip.decompress(raw))[0]["kind"], "json is gzip compressed on request")
c.request("GET", "/ui/api/documents/" + doc, headers={"Authorization": "Bearer " + admin, "Accept-Encoding": "gzip"})
r = c.getresponse()
check(r.getheader("content-encoding") is None and r.read() == PDF, "document downloads are not re-encoded")
for path in ("/ui/api/events", "/ui/api/archive", "/ui/api/devices", "/ui/api/emails", "/ui/api/shares", "/ui/api/events/stream", "/ui/api/sharetargets"):
    if call("GET", path)[0] != 401:
        check(False, "%s needs a login" % path)
check(True, "the new endpoints all need a login")

# ---- search in the text of notebooks: a notebook with typed text is found by a word in it
nb = "5e5e5e5e-0000-4000-8000-00000000e2e5"
buf = io.BytesIO()
with zipfile.ZipFile(buf, "w") as z:
    z.writestr(nb + ".metadata", json.dumps({"visibleName": "Typed notes", "type": "DocumentType", "parent": "", "lastModified": "1700000000000"}))
    z.writestr(nb + ".content", json.dumps({"fileType": "notebook", "formatVersion": 2, "cPages": {"pages": [{"id": "p1"}]}}))
    with open(os.path.join(os.path.dirname(__file__), "..", "fixtures", "rm6", "Bold_Heading_Bullet_Normal.rm"), "rb") as f:
        z.writestr(nb + "/p1.rm", f.read())
b2 = "----feat"
body = ("--%s\r\nContent-Disposition: form-data; name=\"parent\"\r\n\r\nroot\r\n--%s\r\nContent-Disposition: form-data; name=\"file\"; filename=\"Typed notes.rmdoc\"\r\nContent-Type: application/zip\r\n\r\n" % (b2, b2)).encode() + buf.getvalue() + ("\r\n--%s--\r\n" % b2).encode()
st, up, _ = call("POST", "/ui/api/documents/upload", admin, body, {"Content-Type": "multipart/form-data; boundary=" + b2})
check(st == 200, "a notebook with typed text is uploaded: %s" % st)
typed_id = up[0]["ID"] if st == 200 else ""
found = []
for _ in range(30):
    st, res, _ = call("GET", "/ui/api/search?q=" + urllib.parse.quote("letter of the ALPHABET"), admin)
    found = [d for d in res.get("documents", [])] if st == 200 else []
    if found:
        break
    time.sleep(0.5)
check(len(found) == 1 and found[0]["id"] == typed_id and found[0]["pages"][0]["page"] == 1 and found[0]["pages"][0]["from"] == "typed"
      and "alphabet" in found[0]["pages"][0]["snippet"], "search finds the words in a notebook's typed text: %s" % found)
check(res.get("handwriting") is False, "handwriting is not read without the setting and MyScript keys")
check(call("GET", "/ui/api/search?q=" + urllib.parse.quote("alphabet"), friend)[1]["documents"] == [], "search sees one's own documents only")
check(call("GET", "/ui/api/search?q=a", admin)[0] == 400, "search needs two letters")
check(call("GET", "/ui/api/search?q=alphabet")[0] == 401, "search needs a login")
# the tablet's own search fetches the same text: what changed, then each page
code = call("GET", "/ui/api/newcode", admin)[1]
st, dev2, _ = call("POST", "/token/json/2/device/new", body={"code": code, "deviceDesc": "remarkable", "deviceID": "tablet-2"})
st, tab, _ = call("POST", "/token/json/2/user/new", dev2.decode())
tab = tab.decode()
check(call("GET", "/search/v1/settings", tab)[1] == {"searchEnabled": False}, "the tablet's search is off without MyScript keys")
st, delta, _ = call("GET", "/search/v1/delta", tab, headers={"rm-expect-version": "2"})
mine = [c for c in delta.get("changed", [])] if st == 200 else []
check(st == 200 and delta["version"] == 2 and delta["latest"] is True and [(c["entryId"], c["pageId"]) for c in mine] == [(typed_id, "p1")]
      and mine[0]["generation"] <= delta["generation"], "the delta lists the page that changed: %s" % delta)
st, page, _ = call("GET", "/search/v1/%s/p1" % typed_id, tab)
check(st == 200 and page["type"] == "DocumentType" and len(page["digital"]) == 1 and "alphabet" in page["digital"][0]["content"] and "handwritten" not in page,
      "the page carries its typed text as a list of entries: %s" % page)
check(call("GET", "/search/v1/delta", tab, headers={"If-None-Match": str(delta.get("generation", 0))})[0] == 304, "a tablet that is up to date gets nothing")
check(call("GET", "/search/v1/%s/nope" % typed_id, tab)[0] == 404 and call("GET", "/search/v1/delta")[0] == 401, "unknown pages and missing tokens are refused")
check(call("POST", "/search/v1/error", tab, {"error": "test"})[0] == 200, "the tablet can report a page it could not take")
for path in ["/integrations/v2/storage/gone/folders/cm9vdA==", "/integrations/v2/storage/gone/files/eA==/metadata", "/integrations/v2/storage/gone/files/eA=="]:
    check(call("GET", path, tab)[0] == 404, "a storage integration the account no longer has is a 404, not a 500: %s" % path)
call("DELETE", "/ui/api/devices/tablet-2", admin)
call("DELETE", "/ui/api/documents/" + typed_id, admin)

# ---- connecting a cloud account: the round trip through the provider's sign-in
host = "%s:%d" % (base.hostname, base.port)
origin = "http://" + host
st, prov, _ = call("GET", "/ui/api/integrations/oauth", admin)
check(st == 200 and prov["providers"] == {"dropbox": True, "google": False, "onedrive": False}, "the providers with an app are named: %s" % prov)
st, err, _ = call("POST", "/ui/api/integrations/oauth/google/start", admin, {"name": "Drive", "origin": origin})
check(st == 400 and "RM_GOOGLE_CLIENT_ID" in err["error"], "a provider without an app says which settings it needs")
st, err, _ = call("POST", "/ui/api/integrations/oauth/dropbox/start", admin, {"name": "Box", "origin": "https://evil.example.com"})
check(st == 400, "the sign-in only returns to this server")
st, started, hdr = call("POST", "/ui/api/integrations/oauth/dropbox/start", admin, {"name": "Box", "origin": origin}, {"Host": host})
cookie = hdr.get("set-cookie", "")
check(st == 200 and started["url"].startswith("https://www.dropbox.com/oauth2/authorize?client_id=e2e-dropbox-key")
      and "redirect_uri=" + urllib.parse.quote(origin + "/ui/api/integrations/oauth/callback", safe="") in started["url"], "start gives the provider's sign-in address: %s" % started)
check("rm_oauth=" in cookie and "SameSite=Lax" in cookie and "HttpOnly" in cookie, "start sets the browser's half of the check: %s" % cookie)
state = urllib.parse.parse_qs(urllib.parse.urlparse(started["url"]).query)["state"][0]
nonce = cookie.split("rm_oauth=")[1].split(";")[0]
cb = "/ui/api/integrations/oauth/callback?code=x&state=" + urllib.parse.quote(state)
st, _, hdr = call("GET", cb)
check(st == 303 and "oauth_error=" in hdr["location"] and "another%20browser" in hdr["location"], "a callback from another browser is refused: %s" % hdr.get("location"))
st, _, hdr = call("GET", cb + "&error=access_denied", headers={"Cookie": "rm_oauth=" + nonce})
check(st == 303 and "access_denied" in urllib.parse.unquote(hdr["location"]), "a refusal at the provider comes back as a message")
st, _, hdr = call("GET", cb, headers={"Cookie": "rm_oauth=" + nonce})
check(st == 303 and "used%20already" in hdr["location"], "a sign-in works once")
st, ints, _ = call("GET", "/ui/api/integrations", admin)
check(not any(i["Provider"] == "dropbox" for i in ints), "nothing is connected by a refused sign-in")
st, err, _ = call("POST", "/ui/api/integrations", admin, {"name": "Sneaky", "provider": "onedrive", "accesstoken": "x"})
check(st == 400, "a cloud account is only added by connecting it")
st, _, _ = call("GET", "/ui/api/integrations/oauth")
check(st == 401, "the providers list needs a login")

# cleanup so the other checks see the account they expect
call("DELETE", "/ui/api/documents/" + doc, admin)
call("DELETE", "/ui/api/documents/" + sub["ID"], admin)
call("DELETE", "/ui/api/documents/" + folder["ID"], admin)
sys.exit(1 if problems else 0)
