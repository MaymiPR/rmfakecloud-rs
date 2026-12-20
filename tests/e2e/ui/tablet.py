# The tablet: its link, its folders and tabs, backups, files, software, Add a tablet and Pair.
# Run by ui.py in one namespace with the other areas, in its order: what an area before this one set up is here.

# the other ways to connect are tucked away: the Devices page asks for no code and shows no code or command
codes = []
def note_newcode(r):
    if r.url.endswith("/newcode"):
        codes.append(r.url)
page.on("request", note_newcode)
page.goto(base + "/devices")
page.get_by_role("link", name="Pair with a code").wait_for(timeout=15000)
page.wait_for_timeout(500)
check(codes == [] and page.locator("output").count() == 0 and page.get_by_label("Lines to paste to add a tablet").count() == 0, "the Devices page shows no code or command, and asks for no code: %s" % codes)
page.get_by_role("link", name="Pair with a code").click()
page.wait_for_url("**/devices/other-ways", timeout=15000)
check(codes == [] and page.locator("output").count() == 0 and page.locator(".way-row[aria-expanded=true]").count() == 0, "both ways are closed at first, and no code is made")
page.get_by_role("button", name="Pair with a code").click()
page.wait_for_function("() => /^[a-z]{8}$/.test(document.querySelector('output')?.innerText || '')", timeout=15000)
check(len(codes) == 1, "opening Pair with a code makes a code: %s" % codes)
# the server says events were dropped (reload): one may have been a pairing, so the next code shows
page.evaluate("() => window.dispatchEvent(new CustomEvent('rmfakecloud:changed', {detail: {kind: 'reload', missed: 2}}))")
for _ in range(50):
    if len(codes) >= 2:
        break
    page.wait_for_timeout(100)
check(len(codes) == 2, "dropped events (reload) make a new code, as a pairing does: %s" % codes)
page.wait_for_function("() => /^[a-z]{8}$/.test(document.querySelector('output')?.innerText || '')", timeout=15000)
page.remove_listener("request", note_newcode)
shown = page.inner_text("output")
page.context.grant_permissions(["clipboard-read", "clipboard-write"])
page.locator(".way.open").get_by_role("button", name="Copy").click()
page.wait_for_timeout(300)
check(page.evaluate("navigator.clipboard.readText()") == shown, "Copy puts the code on the clipboard")
page.get_by_role("button", name="Set up from a computer").click()
check(page.locator(".way-row[aria-expanded=true]").count() == 1 and page.locator("output").count() == 0, "one way is open at a time")
page.wait_for_function("() => /\\s[a-z]{8}\"\\s*$/.test(document.querySelector('[aria-label=\"Lines to paste to add a tablet\"]')?.innerText || '')", timeout=15000)
page.get_by_text(re.compile("sha256 before it runs it: [0-9a-f]{64}")).wait_for(timeout=15000)
setup = page.get_by_label("Lines to paste to add a tablet").inner_text()
order = page.evaluate("() => { const f = document.querySelector('.way.open input'), c = document.querySelector('[aria-label=\"Lines to paste to add a tablet\"]'); return !!f && !!(f.compareDocumentPosition(c) & Node.DOCUMENT_POSITION_FOLLOWING); }")
check(order, "the tablet's address comes before the commands that use it")
page.locator(".way.open").get_by_role("button", name="Copy").first.click()
page.wait_for_timeout(300)
copied = page.evaluate("navigator.clipboard.readText()")
check(copied.replace("\r\n", "\n").strip() == setup.strip(), "Copy puts the commands on the clipboard: %r" % copied)
check("rmfakecloud-rs-setup.sh" in setup and "homecloud" not in setup and re.search(r' [a-z]{8}"$', setup.rstrip()), "Add a tablet shows the commands with the pairing code: %s" % setup)
link = page.get_by_role("link", name="rmfakecloud-rs-setup.sh")
check(link.get_attribute("href") == "/tablet/rmfakecloud-rs-setup.sh" and link.get_attribute("download") == "rmfakecloud-rs-setup.sh", "Set up from a computer downloads rmfakecloud-rs-setup.sh")
repair_line = page.get_by_label("Line to paste after an update").inner_text().strip()
check("sh /home/root/rmfakecloud-rs-setup.sh --repair" in repair_line and "sh /home/root/homecloud-setup.sh --repair" in repair_line, "Repair after update is one line, which also finds the file under its earlier name: %s" % repair_line)
served = page.request.get(base + "/tablet/rmfakecloud-rs-setup.sh")
old_address = page.request.get(base + "/tablet/setup.sh")
check(old_address.ok and old_address.body() == served.body(), "the earlier address still serves the same script")
check(served.ok and served.text().startswith("#!/bin/sh") and "#==> pairing-3.29.qmd" in served.text(), "the setup script is served with its patches")
check("echo '%s  /home/root/rmfakecloud-rs-setup.sh' | sha256sum -c && sh " % hashlib.sha256(served.body()).hexdigest() in setup,
      "the reMarkable checks the served script's sha256 before it runs it: %s" % setup)
page.goto(base + "/devices")
page.locator(".device-row").first.wait_for(timeout=15000)
check(True, "devices page lists the paired client")
first_row = page.locator(".device-row").first
check(first_row.locator(".k-status").count() == 1 and first_row.locator(".k-chev").count() == 1, "each device is one row: what it is, its state and a chevron")
check(page.locator(".device-row .s").count() == 0 and page.locator(".device-row .ri").count() == 0, "a row is its name and its one status mark: no version, state line or last seen")
check(page.get_by_role("button", name="Unpair").count() == 0 and page.get_by_role("button", name="Link").count() == 0, "the list itself has no actions")
check(page.locator("[title]").count() == 0, "no browser tooltips on Devices")
check("Everything paired" not in page.inner_text("main"), "Devices and apps is its name alone, with no sentence under it")
# dropped events (reload) read the tablets' links again, as a pairing does: a missed pairing shows its link
link_reads = []
def note_links(r):
    if re.search(r"/ui/api/tablets(\?.*)?$", r.url) and r.method == "GET":
        link_reads.append(r.url)
page.on("request", note_links)
page.evaluate("() => window.dispatchEvent(new CustomEvent('rmfakecloud:changed', {detail: {kind: 'reload', missed: 1}}))")
for _ in range(50):
    if link_reads:
        break
    page.wait_for_timeout(100)
page.remove_listener("request", note_links)
check(len(link_reads) >= 1, "dropped events (reload) read the tablets' links again on Devices: %s" % link_reads)
labels = [t.strip() for t in page.locator(".devices-page .k-label").all_inner_texts()]
check("APPS" in [l.upper() for l in labels] and page.locator(".device-row", has_text="desktop").count() == 1, "an app is listed under Apps: %s" % labels)
check(page.locator(".device-row", has_text="desktop").locator(".k-status", has_text="Connected").locator(".k-dot.ok").count() == 1, "a device that synced just now is Connected, in green")
shot("devices")
page.locator(".device-row", has_text="desktop").click()
page.wait_for_url("**/tablet/*", timeout=15000)
# the head names the tablet once its list is read
page.locator(".tablet-head .tablet-name", has_text="desktop").wait_for(timeout=15000)
check(page.locator(".tablet-tabs a.on").inner_text() == "Overview", "a tablet's page has its name over its tabs")
check(page.locator("a.k-back", has_text="Devices and apps").count() == 1 and page.locator(".crumbs").count() == 0 and page.get_by_role("heading", name="desktop", level=1).count() == 1,
      "a device opens its own page, with a way back to Devices and apps and no trail")
need_link = page.locator("[data-need=link]")
check(need_link.locator(".t").inner_text() == "Not linked to this server" and need_link.get_by_role("button", name="Link", exact=True).count() == 1 and page.get_by_text("Paired", exact=True).count() == 0,
      "an unlinked device's page offers Link in Needs you, with its one button")
check(page.locator(".tablet-line .k-dot.ok").count() == 1 and page.locator(".tablet-line").inner_text().strip().startswith(("Active", "Connected")) and page.locator(".tablet-page .state-row").count() == 0,
      "a device that synced just now says so in green under its name, with no header card: %s" % page.locator(".tablet-line").inner_text())
# This tablet: the Overview's card that opens Manage, pressed as a whole
MANAGE_ROW = lambda: page.locator(".ov-cards .k-tile[aria-label='This tablet'] a.card-press")
MANAGE_ROW().click()
page.get_by_role("button", name="Remove tablet", exact=True).wait_for(timeout=5000)
page.locator("details.k-fold summary", has_text="Details").click()
facts = [t.strip() for t in page.locator("details.k-fold .k-facts dt").all_inner_texts()]
check(facts[:1] == ["Model"] and "Device id" in facts and page.get_by_role("button", name="Rename", exact=True).count() == 1, "Manage opens to the name, its Details folded (Model and Device id), and Remove tablet: %s" % facts)
remove_pick("Unpair")
check(page.locator("dialog[open]").count() == 1 and page.locator("dialog[open]").get_by_role("heading").inner_text().startswith("Unpair"),
      "an unlinked tablet's Remove tablet offers Unpair under Advanced, open, and picking it opens Unpair's own dialog")
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check(page.locator(".tablet-more").count() == 0 and page.get_by_role("heading", name="Manage", level=1).count() == 1 and page.locator("a.k-back", has_text="desktop").count() == 1, "an unlinked tablet's Manage is a page of its own, with a way back to the tablet")
# Unpair: an unlinked tablet shows it at its next sync; a failure stays on the row, a success takes the row away
manage = page.url
gone = manage.split("/tablet/")[1].split("/")[0]
page.route("**/ui/api/devices/*", lambda r: r.fulfill(status=500, content_type="application/json", body='{"error": "the disk is full"}') if r.request.method == "DELETE" else r.fallback())
asked = remove_pick("Unpair").inner_text()
check("On the tablet it will show as disconnected at its next sync." in asked and "Nothing is sent to the tablet" in asked, "an unlinked tablet's Unpair says the tablet shows it at its next sync, and that nothing is sent to it: %s" % asked)
page.locator("dialog[open]").get_by_role("button", name="Unpair").click()
failed = page.locator(".tablet-section .k-result.failed")
failed.wait_for(timeout=5000)
check("Could not unpair: the disk is full" in failed.inner_text() and failed.get_by_role("button", name="Try again").is_enabled(), "a failed Unpair says why where it was pressed, and can be tried again")
page.unroute("**/ui/api/devices/*")
# the device as the server lists it once unpaired: gone, and the tablet's next sync can not bring it back
# read straight from the server: a response the page fetched can lose its body to the next reload
kept = json.dumps([d for d in page.request.get(base + "/ui/api/devices").json() if d["id"] != gone])
page.route("**/ui/api/devices/*", lambda r: r.fulfill(status=200, content_type="application/json", body='{"tablet": "next-sync"}') if r.request.method == "DELETE" else r.fallback())
page.route("**/ui/api/devices", lambda r: r.fulfill(status=200, content_type="application/json", body=kept))
failed.get_by_role("button", name="Try again").click()
page.locator("dialog[open]").get_by_role("button", name="Unpair").click()
page.wait_for_url("**/devices", timeout=10000)
page.get_by_text("Unpaired desktop").first.wait_for(timeout=5000)
check(page.locator(".device-row", has_text="desktop").count() == 0, "an unpaired device's row leaves the list")
page.unroute("**/ui/api/devices/*")
page.unroute("**/ui/api/devices")
page.goto(manage)
page.get_by_role("button", name="Remove tablet", exact=True).wait_for(timeout=10000)
page.locator("a.k-back").click()
check([t.get_attribute("aria-label") for t in page.locator(".ov-cards .k-tile").all()] == ["This tablet"] and MANAGE_ROW().count() == 1 and page.locator(".tablet-tabs a").all_inner_texts() == ["Overview"],
      "an unlinked tablet has its Overview tab and one card, This tablet")
check(page.get_by_role("button", name="Link", exact=True).count() == 1 and page.get_by_role("button", name="Fetch templates").count() == 0, "an unlinked tablet offers Link only")
shot("device")
# a tablet unlinked keeps its backups here: listed to download or delete, restored only once it is linked again
page.route("**/ui/api/tablets/*/backups", lambda r: r.fulfill(status=200, content_type="application/json",
           body=json.dumps({"backups": [{"name": "20261217T180000Z.tar", "size": 104857600}], "job": None})))
page.reload()
kept_row = page.locator(".ob-row", has_text="Link the tablet to restore one.")
kept_row.wait_for(timeout=15000)
check(kept_row.get_by_role("button", name="Back up now").count() == 0 and kept_row.get_by_role("button", name="Load a backup").count() == 0,
      "an unlinked tablet's backups are listed, with nothing that needs the link")
kept_row.get_by_role("button", name="Open").click()
sheet = page.locator("dialog[open]")
check(sheet.get_by_role("link", name="Download").count() == 1 and sheet.get_by_role("button", name="Delete").count() == 1 and sheet.get_by_role("button", name="Restore", exact=True).count() == 0,
      "they can be downloaded or deleted, not restored")
# Delete can not be undone: it waits for its tick, which starts unticked
sheet.get_by_role("button", name="Delete").click()
kept_dialog = page.locator("dialog[open]").last
check(kept_dialog.get_by_role("checkbox", name="Delete this backup for good").count() == 1 and kept_dialog.get_by_role("button", name="Delete").is_disabled(),
      "deleting a backup waits for the tick")
kept_dialog.get_by_role("button", name="Cancel").click()
sheet.get_by_role("button", name="Close").click()
page.unroute("**/ui/api/tablets/*/backups")
page.reload()
page.get_by_role("button", name="Link").wait_for(timeout=15000)
# the tablet link, for an admin: three ways; over the home network or USB the form is the address, the password and
# Link, nothing else. An address outside the private networks is refused before anything is sent, and an address
# where nothing answers says so
page.get_by_role("button", name="Link", exact=True).click()
dialog = page.locator("dialog")
ways = [t.split("\n")[0].strip() for t in dialog.locator(".link-ways button").all_inner_texts()]
check(ways == ["Local", "Tailscale", "USB"] and "command" not in dialog.inner_text().lower() and dialog.locator(".link-ways button span").count() == 0,
      "the link offers three ways side by side, by name alone, and no command: %s" % ways)
tops = dialog.locator(".link-ways button").evaluate_all("(b) => b.map((e) => Math.round(e.getBoundingClientRect().top))")
check(len(set(tops)) == 1, "the three ways stand side by side: %s" % tops)
dialog.get_by_role("button", name="USB").click()
check(dialog.get_by_label("Tablet address").input_value() == "10.11.99.1", "USB fills in the tablet's address over the cable")
dialog.get_by_role("button", name="Back").click()
dialog.get_by_role("button", name="Local", exact=True).click()
form = [l.split("\n")[0].strip() for l in dialog.locator("label.field").all_inner_texts()]
check(form == ["Tablet address", "Root password"] and dialog.locator("input[type=checkbox], details, .notice").count() == 0
      and dialog.locator(".field small").all_inner_texts() == ["On the tablet: Settings, Help, About, Copyrights and licenses."],
      "the local form is the address, the password with where to find it, and Link: %s" % form)
check(dialog.get_by_role("button", name="Link", exact=True).is_disabled(), "Link waits for the address and the password")
dialog.locator("input[type=password]").fill("CHANGE_ME")
dialog.get_by_label("Tablet address").fill("198.51.100.1")
dialog.get_by_role("button", name="Link", exact=True).click()
dialog.get_by_role("alert").wait_for(timeout=15000)
check("not on a private network" in dialog.get_by_role("alert").inner_text(), "the link refuses an address outside the private networks")
def refused(address, said, within=15000):
    dialog.get_by_label("Tablet address").fill(address)
    dialog.locator("input[type=password]").fill("CHANGE_ME")
    dialog.get_by_role("button", name="Link", exact=True).click()
    page.wait_for_function("(s) => new RegExp(s).test(document.querySelector('dialog [role=alert]')?.innerText || '')", arg=said, timeout=within)
refused("127.0.0.1:2222", "port is 22")
check(True, "the form tries the tablet's SSH port only")
refused("127.0.0.1", "this server's own address")
check(True, "the server's own address is refused before anything is sent")
# a failed lookup, a closed port, silence and another SSH server get one answer, after one wait
refused("nothing.invalid", "No reMarkable answered", 20000)
check("Tailscale or USB" in dialog.get_by_role("alert").inner_text() and "command" not in dialog.get_by_role("alert").inner_text(),
      "the link says no tablet answered, and what to do next")
check(dialog.locator("button.primary").count() == 1, "the link dialog has one primary action")
dialog.get_by_role("button", name="Cancel").click()
# the tablet answered: its key is pinned and shown in one line, with an optional check folded; the password goes
# with the key that answered, and a wrong one keeps the form
def answered(usb):
    body = {"device": "x", "address": "10.11.99.1" if usb else "192.0.2.10", "password": usb, "linked": False, "fingerprint": "SHA256:CHANGE_ME" if usb else "", "plan": [], "home": "unknown"}
    probes = []
    page.route("**/probe", lambda route: (probes.append(1), route.fulfill(status=200, content_type="application/json", body=json.dumps(body))))
    page.get_by_role("button", name="Link", exact=True).click()
    dialog.get_by_role("button", name="Local", exact=True).click()
    dialog.get_by_label("Tablet address").fill(body["address"])
    dialog.locator("input[type=password]").fill("CHANGE_ME")
    return probes
answered(False)
sent = []
page.route("**/link", lambda route: (sent.append(route.request.post_data_json), route.fulfill(status=400, content_type="application/json", body=json.dumps({"error": "Wrong password. Try again.", "reach": "error"}))))
dialog.get_by_role("button", name="Link", exact=True).click()
dialog.get_by_role("alert").wait_for(timeout=5000)
check(sent == [] and "not on your home network" in dialog.get_by_role("alert").inner_text() and "Tailscale" in dialog.get_by_role("alert").inner_text()
      and dialog.locator("input[type=password]").count() == 1, "off the home network no password is sent, and the form says what to do instead")
dialog.get_by_role("button", name="Cancel").click()
page.unroute("**/probe")
probes = answered(True)
dialog.get_by_role("button", name="Link", exact=True).click()
dialog.get_by_role("alert").wait_for(timeout=5000)
check(len(sent) == 1 and sent[0].get("confirmed") == "SHA256:CHANGE_ME" and sent[0].get("password") == "CHANGE_ME",
      "Link reads the key, then sends the password with the key that answered")
check(dialog.get_by_role("alert").inner_text().strip() == "Wrong password. Try again." and dialog.get_by_label("Tablet address").count() == 1
      and dialog.locator("input[type=password]").input_value() == "" and "RM_HOME_NETWORKS" not in dialog.inner_text(),
      "a wrong password says so in the form, which stays, and a server that cannot tell the home network links anyway, silently")
check(dialog.get_by_label("The tablet's key").inner_text().strip() == "SHA256:CHANGE_ME" and dialog.locator(".link-key").inner_text().startswith("Tablet key")
      and dialog.locator("details.link-compare").get_attribute("open") is None, "the tablet's key shows in one line, its check folded")
dialog.get_by_text("Check it (optional)").click()
compare = dialog.locator("details.link-compare").inner_text()
check("ssh-keyscan 10.11.99.1 > tablet-keys.txt" in compare and "ssh-keygen -lf tablet-keys.txt" in compare,
      "Check it gives the two commands for the owner's own computer over USB")
dialog.locator("input[type=password]").fill("CHANGE_ME")
dialog.get_by_role("button", name="Link", exact=True).click()
for _ in range(50):
    if len(sent) == 2:
        break
    page.wait_for_timeout(100)
check(len(sent) == 2 and len(probes) == 1, "a second try sends the password again without reading the key again: %d %d" % (len(sent), len(probes)))
page.unroute("**/link")
dialog.get_by_role("button", name="Cancel").click()
page.unroute("**/probe")
# Tailscale: no password. An approval its rules ask for is an expected step, not an error: a calm box with its link
# (a new tab) and Copy, and the dialog asks the server how it goes, pressing nothing again
ts = {"post": (202, {"waiting": True, "approve": "https://login.tailscale.com/a/CHANGE_ME"}), "get": (200, {"waiting": True, "approve": "https://login.tailscale.com/a/CHANGE_ME"})}
ts_calls = []
def ts_route(route):
    ts_calls.append(route.request.method)
    code, body = ts["post" if route.request.method == "POST" else "get"]
    route.fulfill(status=code, content_type="application/json", body=json.dumps(body))
page.route("**/tailscale", ts_route)
page.get_by_role("button", name="Link").click()
dialog.get_by_role("button", name="Tailscale").click()
dialog.get_by_label("Tailscale name or address").fill("remarkable")
dialog.get_by_role("button", name="Link", exact=True).click()
box = dialog.locator(".tailscale-approve")
box.wait_for(timeout=5000)
shown = box.locator("a")
check(dialog.locator("input[type=password]").count() == 0 and shown.get_attribute("href") == "https://login.tailscale.com/a/CHANGE_ME" and shown.get_attribute("target") == "_blank"
      and "Approve it in Tailscale, once" in box.inner_text() and box.get_by_role("button", name="Copy").count() == 1 and dialog.get_by_role("alert").count() == 0,
      "Tailscale asks for no password, and its approval is a calm box with its link and Copy, not an error")
page.wait_for_timeout(4500)
check(ts_calls.count("POST") == 1 and ts_calls.count("GET") >= 1, "the dialog waits, asking the server how it goes: %s" % ts_calls)
# a link that is not Tailscale's own login page is shown as text, never as a link
ts["get"] = (200, {"waiting": True, "approve": "https://example.com/a/CHANGE_ME"})
box.locator("code", has_text="https://example.com/a/CHANGE_ME").wait_for(timeout=5000)
check(box.locator("a").count() == 0, "an approval link that is not Tailscale's login page is plain text")
# the approval never came: the box goes, and the dialog says why
ts["get"] = (400, {"error": "The approval in Tailscale did not come in time, so nothing was written: try again", "reach": "error"})
dialog.get_by_role("alert").wait_for(timeout=5000)
check(dialog.locator(".tailscale-approve").count() == 0 and "did not come in time" in dialog.get_by_role("alert").inner_text(), "an approval that never came ends with why, and the box goes")
dialog.get_by_role("button", name="Cancel").click()
page.unroute("**/tailscale")
links = page.evaluate("async () => (await (await fetch('/ui/api/tablets')).json()).links")
check(links == [], "no tablet is linked: %s" % links)
device = page.evaluate("async () => (await (await fetch('/ui/api/devices')).json())[0].id")
plan = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/fetch-templates')).json()", device)
check([s["kind"] for s in plan["steps"]] == ["read", "keep"], "Fetch templates says it reads the tablet and writes nothing there: %s" % plan)
fonts = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/fetch-fonts')).json()", device)
check([s["kind"] for s in fonts["steps"]] == ["read", "keep"] and fonts["steps"][0]["path"] == "/usr/bin/xochitl", "Fetch fonts reads the interface and writes nothing on the tablet: %s" % fonts)
ran = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/fetch-templates', {method: 'POST'})).status", device)
check(ran == 404, "an action needs a linked tablet: %s" % ran)
patches = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/install-patches')).json()", device)
check([s["path"] for s in patches["steps"]] == ["/home/root/xovi/exthome/qt-resource-rebuilder/homecloud-3.29.qmd", "/home/root/xovi/exthome/qt-resource-rebuilder/pairing-3.29.qmd", "/home/root/.config/homecloud/config.qml"] and all(s["kind"] == "write" for s in patches["steps"]), "Install patches writes the two patches and their config.qml under /home/root only: %s" % patches)
restart = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/restart')).json()", device)
check([s["kind"] for s in restart["steps"]] == ["restart"], "a restart of the interface is its own action: %s" % restart)
ran = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/restart', {method: 'POST'})).status", device)
check(ran == 404, "a restart needs a linked tablet: %s" % ran)
pair = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/pair')).json()", device)
writes = [s["path"] for s in pair["steps"] if s["kind"] == "write"]
system = ("/etc/hosts", "/etc/systemd/system/rmfakecloud-proxy.service", "/usr/local/share/ca-certificates/ca.crt", "/etc/ssl/certs/ca-certificates.crt")
check("/home/root/rmfakecloud/install.sh" in writes and all(p.startswith("/home/root/") or p in system for p in writes), "Pair writes the patches, a code, the proxy's installer and the proxy's own system files only: %s" % writes)
check(any(s["kind"] == "run" for s in pair["steps"]) and pair["steps"][-1]["kind"] == "restart", "Pair says it runs the proxy's installer and restarts the interface: %s" % pair)
tripletap = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/install-tripletap')).json()", device)
tapped = [s["path"] for s in tripletap["steps"] if s["kind"] == "write"]
check(all(p.startswith("/home/root/xovi-tripletap/") or p in ("/etc/systemd/system/xovi-tripletap.service", "/etc/systemd/system/multi-user.target.wants/xovi-tripletap.service") for p in tapped) and tripletap["steps"][-1]["kind"] == "restart", "Install triple-tap writes its own files and its service only: %s" % tapped)
reapply = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/reapply')).json()", device)
check(reapply["steps"][0]["kind"] == "run" and all(s.get("path", "/etc/hosts") in system for s in reapply["steps"]), "Re-apply is the cloud proxy alone: %s" % reapply)
# one action at a time: while one runs, every button of the link waits, not only the one pressed
mine = {"device": device, "reach": "ok", "linked": True, "unpaired": False, "current": True, "version": "3.29.1.0", "product": "reMarkable Paper Pro Move", "tripletap": "", "obsidian": "", "paprika": "", "pairing": None, "pairExpired": False}
held_action = []
page.route("**/ui/api/tablets", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"links": [mine]})))
# this sample tablet has no real link, so its Keep awake reads as not installed wherever Tools shows; the Keep awake
# steps answer it their own way on top of this
AWAKE_NONE = lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps(
    {"installed": False, "version": "", "repair": False, "switch": "off", "holding": False, "reasons": [], "until": 0}))
page.route("**/ui/api/tablets/*/keep-awake", AWAKE_NONE)
# this tablet is linked here only on the page, so its update plan is answered here too: nothing to update, until a step
# says otherwise (the server answers 404 for a tablet it does not have linked)


def plan_none(r):
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"plan": {"id": "none", "steps": [], "breaks": [], "notes": []}, "run": None}))


page.route("**/ui/api/tablets/*/update-plan**", plan_none)
page.route("**/actions/reapply", lambda r: held_action.append(r) if r.request.method == "POST" else r.continue_())
# the tablet's page reads the tablet as it opens, quietly: what changed on the tablet shows without Check link
reads = []
# the tablet's slots, read by the OS folder: none here until the OS step says what they are
page.route("**/ui/api/tablets/*/os", lambda r: r.fulfill(status=200, content_type="application/json", body="{}"))
page.route("**/ui/api/tablets/*/check*", lambda r: (reads.append(1), r.fulfill(status=200, content_type="application/json", body=json.dumps(mine))))
# an update waits: a quiet dot on the tablet's row in the list, and the link's row on its page says it in one line
mine.update({"current": False, "updates": 2, "pieces": {"dispatcher": {"state": "update", "installed": "15", "pinned": "16"}, "patches": {"state": "changed", "pinned": "66f8b58b"}, "tripletap": {"state": "none", "pinned": "v1.1.1"}}})
page.goto(base + "/devices")
page.locator(".device-row").first.wait_for(timeout=15000)
page.wait_for_timeout(500)
check(page.locator(".device-row .update-dot").count() == 0 and page.locator(".device-row .s").count() == 0, "the list shows only each row's status mark, not its updates: they are on the tablet's page")
page.goto(base + "/devices/" + device)
page.locator("[data-need=link-software]").wait_for(timeout=15000)
page.wait_for_timeout(500)
check(len(reads) == 1 and page.locator("[role=status], .toast").filter(has_text="The link works").count() == 0, "opening the tablet's page reads the tablet once, with no toast: %d" % len(reads))
# the page as the owner has it: the name and its line over the tabs, then Needs you, six cards and the Log; no header
# card and no folder rows, since the tabs and the cards open everything (the older folder addresses still work)
SLUG = {"Cloud": "cloud", "Interface": "interface", "reMarkable OS": "software", "Tools": "tools", "Backups": "backups", "Manage": "manage"}
def folder(name):
    page.goto(base + "/tablet/" + device + "/" + SLUG[name])
    page.locator(".tablet-section").wait_for(timeout=15000)
    return page.locator(".tablet-section")
def front():
    page.goto(base + "/tablet/" + device)
    page.locator(".ov-cards").wait_for(timeout=15000)
page.locator(".ov-cards .k-tile[aria-label=Upgrades]").wait_for(timeout=15000)
page.wait_for_timeout(500)
card = lambda name: page.locator(".ov-cards .k-tile[aria-label='%s']" % name)
cards = [t.get_attribute("aria-label") for t in page.locator(".ov-cards .k-tile").all()]
mods_set_up = page.evaluate("async () => !!(await (await fetch('/ui/api/mods')).json()).added")
check(cards == ["Sync", "Backup", "reMarkable OS"] + (["Mods"] if mods_set_up else []) + ["Upgrades", "This tablet"],
      "a linked tablet's Overview has the cards Sync, Backup, reMarkable OS, Mods once mods are set up, Upgrades and This tablet: %s" % cards)
check(card("reMarkable OS").locator(".v").inner_text() == "3.29.1.0", "the reMarkable OS card says the version that runs")
check(any(w in card("reMarkable OS").inner_text() for w in ("Supported", "Not supported yet")) and "Tested" not in card("reMarkable OS").inner_text(),
      "the OS card says Supported or Not supported yet: %s" % card("reMarkable OS").inner_text())
check(page.locator("button.ob-nav").count() == 0 and page.locator(".tablet-page .state-row").count() == 0 and page.locator(".tablet-more").count() == 0
      and page.locator(".ov-cards .k-tile button:not(.card-press), .ov-cards .k-tile .btn").count() == 0,
      "a linked tablet's Overview has no header card, no folder rows and no button inside a card")
hrefs = {n: card(n).locator("a.card-press").get_attribute("href") for n in ["Sync", "Backup", "reMarkable OS", "This tablet"]}
check(hrefs == {"Sync": "/tablet/%s/cloud" % device, "Backup": "/tablet/%s/backups" % device, "reMarkable OS": "/tablet/%s/software" % device, "This tablet": "/tablet/%s/manage" % device},
      "each card is one link to its place: %s" % hrefs)
tops = [round(card(n).bounding_box()["y"]) for n in cards]
check(len(set(tops[:3])) == 1 and len(set(tops[3:])) == 1 and tops[3] > tops[0] if len(cards) == 6 else len(set(tops[:3])) == 1, "at 1280 px the cards are two rows of three: %s" % tops)
# the whole card is the press, from the keyboard too
card("Backup").locator("a.card-press").focus()
page.keyboard.press("Enter")
page.wait_for_url("**/tablet/%s/backups" % device, timeout=15000)
check(True, "a card opens its place from the keyboard")
page.go_back()
page.locator(".ov-cards .k-tile[aria-label=Upgrades]").wait_for(timeout=15000)
page.locator(".what-happened").wait_for(timeout=15000)
labels = [t.strip().lower() for t in page.locator(".k-label").all_inner_texts()]
check("log" in labels and "what happened" not in labels and "updates" not in labels, "What happened is the Log, and Updates is a card: %s" % labels)
# each Log line is whole at every width: its title and cause start right of the dot's column, nothing else is painted
# over them (the shell's rail once was, by a shared class name), and the dot shows
def log_covered():
    return page.evaluate("""() => [...document.querySelectorAll('.k-tl li.ev')].flatMap((li) => {
      li.scrollIntoView({ block: 'center' });
      const rail = li.querySelector('.rail').getBoundingClientRect(), what = li.querySelector('.what');
      const dot = li.querySelector('.rail .k-dot');
      const bad = [];
      if (rail.width > 40) bad.push('the dot column is ' + Math.round(rail.width) + ' px wide');
      if (!dot || !dot.getBoundingClientRect().width) bad.push('no dot');
      for (const line of what.children) {
        const r = line.getBoundingClientRect();
        if (r.left < rail.right - 1) bad.push('the text starts under the dot column');
        const hit = document.elementFromPoint(r.left + 2, r.top + Math.min(r.height / 2, 8));
        if (!hit || !line.contains(hit)) bad.push('covered by ' + (hit ? hit.tagName.toLowerCase() + '.' + hit.className : 'nothing'));
        if (line.scrollWidth > line.clientWidth + 1) bad.push('clipped');
      }
      return bad.length ? [li.innerText.slice(0, 40) + ': ' + bad.join(', ')] : [];
    })""")
long_events = [{"at": "2026-12-19T12:00:00Z", "kind": "sync", "title": "Synced 3 documents", "cause": "They changed on the tablet.", "mood": "ok"},
               {"at": "2026-12-19T11:00:00Z", "kind": "error", "title": "Removing Vellum did not work", "mood": "bad",
                "cause": "Removing Vellum did not finish on the tablet. Try again; if it fails again, restart the tablet.",
                "details": "the tablet did not run vellum-uninstall keep: cat: can't open '/home/root/.vellum/state/x': No such file or directory"}]
page.route("**/ui/api/tablets/*/events*", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps(long_events)))
front()
page.locator(".k-tl li.ev").first.wait_for(timeout=15000)
for w in (1600, 1280, 1000, 800, 375):
    page.set_viewport_size({"width": w, "height": 900})
    page.wait_for_timeout(300)
    page.locator(".k-tl li.ev").first.scroll_into_view_if_needed()
    page.wait_for_timeout(200)
    covered = log_covered()
    check(page.locator(".k-tl li.ev").count() == 2 and covered == [], "at %d px each Log line is whole and uncovered: %s" % (w, covered))
page.set_viewport_size({"width": 1280, "height": 800})
# a failure's line is one plain sentence; what the tablet said folds under Details, shut until it is opened
failed_line = page.locator(".k-tl li.ev", has_text="Removing Vellum did not work")
fold = failed_line.locator("details.k-details")
check(fold.count() == 1 and fold.get_attribute("open") is None and not failed_line.locator("pre").is_visible()
      and "/home/root" not in failed_line.locator(".s").inner_text(), "a failed Log line says what failed and what to do, the raw text folded under Details")
fold.locator("summary").click()
check(failed_line.locator("pre").is_visible() and "No such file or directory" in failed_line.locator("pre").inner_text(), "Details opens to what the tablet said, as it said it")
# the Overview's Server block, for an administrator: one line while all is well, a row with Details per problem
health = page.locator(".server-health")
health.get_by_text("Online").wait_for(timeout=15000)
check(health.locator(".k-row").count() == 1 and "No problems" in health.inner_text() and "free" in health.inner_text(), "an administrator's Overview has one Server line while all is well: %r" % health.inner_text())
sick = {"loops": [{"name": "sync", "lastPass": "2026-01-01T00:00:00Z", "panics": 2, "lastPanic": {"place": "src/sync.rs:10", "at": "2026-01-01T00:00:00Z"}}],
        "kept": [], "disk": {"free": 200 * 1024 ** 2}, "obsidian": [{"account": "test", "secondsAgo": 5, "error": "the vault answered 401"}]}
page.route("**/ui/api/admin/health", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps(sick)))
page.reload()
health.get_by_text("The sync work stopped on an error").wait_for(timeout=15000)
rows = health.locator(".k-row")
check(rows.count() == 3 and "Little free space left" in health.inner_text() and "Obsidian did not sync" in health.inner_text()
      and health.locator("details.k-details").count() == 2 and "401" not in health.locator(".k-row .t").all_inner_texts().__str__(),
      "each problem is a row with one plain sentence, what the server recorded under Details: %r" % health.inner_text())
page.unroute("**/ui/api/admin/health")
page.unroute("**/ui/api/tablets/*/events*")
# six cards, or five when Mods is not set up (the connection not added, or the tablet without xovi and Vellum): the
# five fill their rows, three and then two sharing a row, and two to a row when narrow, the last across both
def boxes():
    page.wait_for_timeout(400)
    return [(t.get_attribute("aria-label"), *(round(v) for v in (lambda b: (b["x"], b["y"], b["x"] + b["width"]))(t.bounding_box()))) for t in page.locator(".ov-cards .k-tile").all()]
def overview_with(added, system):
    page.route("**/ui/api/mods", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"added": added, "tablets": [{"device": device, "upgrades": 0, "readAt": None}]})))
    if system is None:
        mine.pop("system", None)
    else:
        mine["system"] = system
    front()
    page.locator(".ov-cards .k-tile[aria-label=Upgrades]").wait_for(timeout=15000)
    if added and system is None:
        page.locator(".ov-cards .k-tile[aria-label=Mods]").wait_for(timeout=15000)
    page.wait_for_timeout(600)
    b = boxes()
    page.unroute("**/ui/api/mods")
    return b
six = overview_with(True, None)
check([n for n, *_ in six][3] == "Mods" and len(six) == 6 and len({y for _, _, y, _ in six[:3]}) == 1 and len({y for _, _, y, _ in six[3:]}) == 1
      and [x for _, x, _, _ in six[:3]] == [x for _, x, _, _ in six[3:]], "six cards: two rows of three, in one grid: %s" % six)
for why, added, system in [("the Mods connection not added", False, None), ("a tablet without xovi or Vellum", True, {"xovi": "no", "vellum": "no"})]:
    five = overview_with(added, system)
    row1, row2 = five[:3], five[3:]
    check(len(five) == 5 and "Mods" not in [n for n, *_ in five] and len({y for _, _, y, _ in row1}) == 1 and len({y for _, _, y, _ in row2}) == 1
          and row2[0][1] == row1[0][1] and abs(row2[1][3] - row1[2][3]) <= 1 and abs((row2[0][3] - row2[0][1]) - (row2[1][3] - row2[1][1])) <= 1,
          "with %s, no Mods card, and the five fill their rows: three, then two sharing the row: %s" % (why, five))
page.set_viewport_size({"width": 800, "height": 800})
five = overview_with(False, None)
check(len({y for _, _, y, _ in five}) == 3 and five[4][1] == five[0][1] and abs(five[4][3] - five[1][3]) <= 1, "at 800 px five cards are two, two, and the last across the row: %s" % five)
six = overview_with(True, None)
check(len({y for _, _, y, _ in six}) == 3 and abs(six[5][3] - six[1][3]) <= 1 and six[5][1] > six[0][1], "at 800 px six cards are three rows of two: %s" % six)
page.set_viewport_size({"width": 1280, "height": 800})
mine.pop("system", None)
shot("tablet-closed")
page.goto(base + "/tablet/" + device + "/cloud")
page.locator(".tools-tab .k-status").first.wait_for(timeout=15000)
check(page.locator(".tools-tab .k-row", has=page.locator(".t").filter(has_text=re.compile("^rmfakecloud-rs patches$"))).locator(".k-status").all_inner_texts() == ["Changed"] and page.get_by_role("heading", name="Cloud", level=1).count() == 1 and page.locator("a.k-back").count() == 1 and page.locator(".crumbs").count() == 0, "a folder opens as a page of its own, with a way back to the tablet and no trail")
page.reload()
page.locator(".tools-tab .k-status").first.wait_for(timeout=15000)
check(page.locator(".tools-tab .k-row", has=page.locator(".t").filter(has_text=re.compile("^rmfakecloud-rs patches$"))).locator(".k-status").all_inner_texts() == ["Changed"], "a folder's page has its own address: a reload stays on it")
page.locator("a.k-back").click()
need_sw = page.locator("[data-need=link-software]")
need_sw.wait_for(timeout=15000)
check(need_sw.get_by_role("button").all_inner_texts() == ["Link again"] and "Version 15 on the tablet, 16 here." in need_sw.inner_text(),
      "an older link is a Needs you item with one button, Link again: %s" % need_sw.inner_text())
# the Tools tab: the older Cloud, Interface and Tools folders open it; rows in the kit, each its title, state and buttons
# its groups are folders that open in place, one at a time: a row is reached by opening its folder first, each time it
# is used, as a person would after a reload or after opening another folder
OPEN_FOLDER_OF = """t => { for (const r of document.querySelectorAll('.tools-tab .k-foldg-rows .k-row')) {
  const n = r.querySelector('.t');
  if (n && n.textContent.trim() === t) {
    const head = r.closest('.k-foldg').querySelector(':scope > .k-foldg-head');
    if (head.getAttribute('aria-expanded') !== 'true') head.click();
    return true;
  } }
  return !!document.querySelector('.tools-tab .k-row') && [...document.querySelectorAll('.tools-tab .k-row .t')].some((n) => n.textContent.trim() === t); }"""
def open_folder(name):
    head = page.locator(".k-foldg-head", has=page.locator(".t").filter(has_text=re.compile("^%s$" % re.escape(name))))
    head.wait_for(timeout=15000)
    if head.get_attribute("aria-expanded") != "true":
        head.click()
    return page.locator(".k-foldg", has=head)
class ToolsRow:
    def __init__(self, title):
        self.title = title
    def __getattr__(self, name):
        try:
            page.wait_for_function(OPEN_FOLDER_OF, arg=self.title, timeout=5000)
        except Exception:
            pass  # not on the page: the check that follows says so
        return getattr(page.locator(".tools-tab .k-row", has=page.locator(".t").filter(has_text=re.compile("^%s$" % re.escape(self.title)))), name)
TOOLS_ROW = ToolsRow
# text on the Tools tab, whichever folder holds it: that folder is opened first, as a person would
OPEN_FOLDER_WITH = """(t) => {
  for (const g of document.querySelectorAll('.tools-tab .k-foldg')) if (g.textContent.includes(t)) {
    const head = g.querySelector(':scope > .k-foldg-head');
    if (head.getAttribute('aria-expanded') !== 'true') head.click();
    return true;
  }
  return [...document.querySelectorAll('.tools-tab')].some((e) => e.textContent.includes(t)); }"""
def tools_text(text, timeout=15000):
    page.wait_for_function(OPEN_FOLDER_WITH, arg=text, timeout=timeout)
    page.get_by_text(text).wait_for(timeout=timeout)
FOLDERS = lambda: [t.strip() for t in page.locator(".k-foldg-head .t").all_inner_texts()]
tmarks = lambda title: [t.strip() for t in TOOLS_ROW(title).locator(".k-status").all_inner_texts()]
tbuttons = lambda title: [b.strip() for b in TOOLS_ROW(title).get_by_role("button").all_inner_texts()]
tab = folder("Tools")
tab.locator(".tools-tab").wait_for(timeout=15000)
# the older link needs you: its folder opens by itself and says so, and the others stay closed
link_heads = page.locator(".k-foldg-head")
check(link_heads.first.get_attribute("aria-expanded") == "true" and link_heads.first.locator(".k-status").inner_text().strip() == "Needs you"
      and set(h.get_attribute("aria-expanded") for h in link_heads.all()[1:]) == {"false"},
      "the folder that needs you is open by itself, its head says so, and the others are closed: %s" % [h.inner_text().split("\n")[0] for h in link_heads.all()])
check(tmarks("rmfakecloud-rs patches") == ["Changed"] and tab.get_by_role("button", name="Reinstall", exact=True).count() == 0 and tab.get_by_role("button", name="Install", exact=True).count() == 0
      and tab.locator(".k-notice", has_text="link software").count() == 1, "while the link is older, the pieces show their state only, and one line says why")
check(tab.locator("a[href*='/mods']").count() == 0 and tab.locator(".k-dot.bad").count() == 0, "Extras is a list on the Tools tab, not a way to the mods, and an extra not installed is no fault")
check(folder("Cloud").locator(".tools-tab").count() == 1 and folder("Interface").locator(".tools-tab").count() == 1, "the older Cloud and Interface addresses open the Tools tab")
mine.update({"current": True, "updates": 0, "pieces": {"dispatcher": {"state": "current", "installed": "16", "pinned": "16"}, "patches": {"state": "current", "installed": "66f8b58b", "pinned": "66f8b58b"}, "tripletap": {"state": "current", "installed": "v1.1.1", "pinned": "v1.1.1"}, "proxy": {"state": "current", "installed": "v0.0.11", "pinned": "v0.0.11"}}})
tab = folder("Tools")
# nothing needs you now, so every folder starts closed: the one with the line opens
TOOLS_ROW("rmfakecloud-rs patches").locator(".k-status", has_text="Installed").wait_for(timeout=15000)
patchrow = TOOLS_ROW("rmfakecloud-rs patches")
check(tbuttons("rmfakecloud-rs patches") == ["Reinstall"] and tmarks("rmfakecloud-rs patches") == ["Installed"] and patchrow.locator(".k-dot.ok").count() == 1, "installed at the pinned version: Installed in green, with a quiet Reinstall")
check(tbuttons("Reconnect") == ["Reconnect"] and tbuttons("Syncing") == ["Sync now"] and TOOLS_ROW("Health check").get_by_role("button", name="Check now").count() == 1,
      "the Tools tab opens on the health check, then Syncing with Sync now and Reconnect for after a software update")
check(FOLDERS() == ["Link to this server", "Server packages", "On the tablet", "This tablet"], "with nothing read on the tablet, four folders, the tablet itself last: %s" % FOLDERS())
# a folder: one line while closed, saying whether it needs you; opening one closes the others
tab = folder("Tools")
heads = page.locator(".k-foldg-head")
check(all(h.locator(".k-status", has_text="Needs you").count() == 0 for h in heads.all()) and [h.get_attribute("aria-expanded") for h in heads.all()].count("true") <= 1,
      "with nothing needing you no folder says Needs you, and only a folder you opened is open")
check(page.locator(".k-foldg").nth(1).locator(".k-foldg-rows").is_hidden() and page.locator(".k-foldg").nth(1).locator(".k-foldg-head .s").inner_text().strip() != "",
      "a closed folder shows one line and none of its rows")
open_folder("On the tablet")
check([h.get_attribute("aria-expanded") for h in heads.all()] == ["false", "false", "true", "false"] and TOOLS_ROW("File Browser").is_visible(), "opening one folder closes the others")
page.locator(".k-foldg-head", has=page.locator(".t").filter(has_text=re.compile("^On the tablet$"))).click()
check([h.get_attribute("aria-expanded") for h in heads.all()] == ["false", "false", "false", "false"], "pressing an open folder's head closes it")
# the tablet itself is on Tools too, as the Overview's This tablet card opens it: Manage's rows in the folder's own frame
manage_fold = open_folder("This tablet")
check(TOOLS_ROW("Name").is_visible() and manage_fold.get_by_role("button", name="Remove tablet").count() == 1 and manage_fold.locator(".k-label").count() == 0 and manage_fold.locator(".k-group .k-group").count() == 0,
      "This tablet holds Manage's rows, Name and Remove tablet among them, in the folder's own frame")
page.locator(".k-foldg-head", has=page.locator(".t").filter(has_text=re.compile("^This tablet$"))).click()
check(page.locator(".tablet-health").is_visible() and page.locator(".tablet-health, .k-foldg").first.evaluate("e => e.classList.contains('tablet-health')"), "the health check stays above the folders, never in one")
# Keep awake: the tablet's own mod. Installed, a switch shows the tablet's answer and what holds it; a press sends the
# switch and shows the line the tablet gives back. Not installed, the row says what it does and Install asks first;
# with no release on this server it says so and offers nothing; after a software update, Repair asks first. Neither
# restarts anything
awake_now = {"installed": True, "version": "0.1.0", "repair": False, "switch": "off", "holding": True, "reasons": ["paprika"], "until": 1766150000}
awake_calls = []
def answer_awake(r):
    sent = r.request.post_data_json if r.request.method == "PUT" else None
    awake_calls.append((r.request.method, r.request.url.split("/ui/api/tablets/")[1], sent))
    if r.request.method == "PUT":
        awake_now.update({"switch": "on" if sent["on"] else "off", "reasons": ["switch", "paprika"] if sent["on"] else ["paprika"]})
    if r.request.method == "POST":
        gone = r.request.url.endswith("/remove-keepawake")
        awake_now.update({"repair": False, "installed": not gone, "version": "" if gone else "0.1.0", "switch": "off" if gone else awake_now["switch"], "holding": False if gone else awake_now["holding"]})
        r.fulfill(status=200, content_type="application/json", body="{}")
        return
    r.fulfill(status=200, content_type="application/json", body=json.dumps(awake_now))
page.route("**/ui/api/tablets/*/keep-awake", answer_awake)
page.route("**/ui/api/tablets/*/actions/*-keepawake", answer_awake)
tab = folder("Tools")
awake = TOOLS_ROW("Keep awake")
awake.get_by_role("switch", name="Keep awake").wait_for(timeout=15000)
check("Held by a Paprika timer until " in awake.inner_text() and "stays unlocked and uses battery" not in awake.inner_text() and not awake.get_by_role("switch").is_checked(),
      "Keep awake shows the tablet's own state: off, held by a Paprika timer, with no battery sentence: %s" % awake.inner_text())
check(awake.get_by_role("button", name="Remove").count() == 0 and TOOLS_ROW("Remove Keep awake").locator("button.danger", has_text="Remove").count() == 1,
      "Keep awake's Remove is red, on a row of its own under the switch")
awake.get_by_role("switch", name="Keep awake").click()
page.wait_for_function("() => { const s = document.querySelector('.tools-tab input[role=switch][aria-label=\"Keep awake\"]'); return s && s.checked && !s.disabled; }", timeout=10000)
check(awake_calls[-1] == ("PUT", device + "/keep-awake", {"on": True}) and awake.locator(".k-status").inner_text().strip() == "Awake", "the switch sends on, and shows the tablet's answer: %s" % awake_calls[-1:])
awake_now.update({"installed": False, "version": "", "switch": "off", "holding": False, "reasons": [], "until": 0})
tab = folder("Tools")
awake.get_by_role("button", name="Install").wait_for(timeout=15000)
check(awake.locator(".k-status").inner_text().strip() == "Not installed" and awake.get_by_role("switch").count() == 0, "without the mod, Keep awake says Not installed and offers Install")
awake.get_by_role("button", name="Install").click()
asked = page.locator("dialog[open]")
check("No restart" in asked.inner_text() and "stays unlocked and uses battery" in asked.inner_text() and "Settings, Battery" in asked.inner_text() and not any(m == "POST" for m, _, _ in awake_calls),
      "Install asks first, says it restarts nothing and that the tablet stays unlocked while on, and sends nothing yet")
asked.get_by_role("button", name="Install").click()
awake.get_by_role("switch", name="Keep awake").wait_for(timeout=10000)
check([u for m, u, _ in awake_calls if m == "POST"] == [device + "/actions/install-keepawake"], "confirmed, Install runs install-keepawake once and the switch shows: %s" % awake_calls[-2:])
awake_now.update({"installed": False, "version": ""})
mine.setdefault("pieces", {})["keepawake"] = {"state": "unavailable", "installed": "", "pinned": ""}
tab = folder("Tools")
awake.get_by_text("Keep awake is not released yet.").wait_for(timeout=15000)
check(awake.get_by_role("button").count() == 0, "with no release on this server, Keep awake says so and offers nothing")
mine["pieces"]["keepawake"]["pinned"] = "0.1.0"
tab = folder("Tools")
awake.get_by_text("Keep awake is for the Paper Pro family.").wait_for(timeout=15000)
check(awake.get_by_role("button").count() == 0, "on a tablet that can not run it, Keep awake says it is for the Paper Pro family and offers nothing")
mine["pieces"]["keepawake"]["pinned"] = ""
# installed by the mod's own installer while this server has no release yet: the tablet's line comes first, so the
# switch works
awake_now.update({"installed": True, "version": "0.1.0", "switch": "off", "holding": False, "reasons": [], "until": 0})
tab = folder("Tools")
awake.get_by_role("switch", name="Keep awake").wait_for(timeout=15000)
check(awake.get_by_text("not released").count() == 0 and awake.locator(".k-status").inner_text().strip() == "Off", "installed on a tablet while the piece is unavailable here, Keep awake still shows its working switch")
awake.get_by_role("switch", name="Keep awake").click()
page.wait_for_function("() => { const s = document.querySelector('.tools-tab input[role=switch][aria-label=\"Keep awake\"]'); return s && s.checked && !s.disabled; }", timeout=10000)
check(awake_calls[-1] == ("PUT", device + "/keep-awake", {"on": True}), "and its switch sends on: %s" % awake_calls[-1:])
# Remove: dangerous, asked first with Cancel focused, then remove-keepawake once
TOOLS_ROW("Remove Keep awake").get_by_role("button", name="Remove").click()
asked = page.locator("dialog[open]")
check("No restart" in asked.inner_text() and asked.evaluate("d => document.activeElement && document.activeElement.textContent.trim()") == "Cancel" and [m for m, _, _ in awake_calls].count("POST") == 1,
      "Remove asks first with Cancel focused, says it restarts nothing, and sends nothing yet")
asked.get_by_role("button", name="Remove").click()
awake.get_by_text("Keep awake is not released yet.").wait_for(timeout=10000)
check([u for m, u, _ in awake_calls if m == "POST"][-1:] == [device + "/actions/remove-keepawake"], "confirmed, Remove runs remove-keepawake and the row reads the tablet again: %s" % awake_calls[-2:])
awake_now.update({"installed": False, "version": "", "switch": "off", "holding": False, "reasons": []})
mine["pieces"].pop("keepawake")
awake_now.update({"installed": True, "version": "0.1.0", "repair": True})
tab = folder("Tools")
posts = [m for m, _, _ in awake_calls].count("POST")
awake.get_by_role("button", name="Repair").click()
asked = page.locator("dialog[open]")
check("No restart" in asked.inner_text() and [m for m, _, _ in awake_calls].count("POST") == posts, "Repair asks first, says it restarts nothing, and sends nothing yet")
asked.get_by_role("button", name="Repair").click()
awake.get_by_role("switch", name="Keep awake").wait_for(timeout=10000)
check([u for m, u, _ in awake_calls if m == "POST"][-1:] == [device + "/actions/repair-keepawake"], "confirmed, Repair runs repair-keepawake and the switch is back: %s" % awake_calls[-2:])
page.unroute("**/ui/api/tablets/*/keep-awake", answer_awake)
page.unroute("**/ui/api/tablets/*/actions/*-keepawake")
tab = folder("Tools")
check("command" not in tab.inner_text().lower(), "the Tools tab never says command")
# Sync now: the server tells the tablet to sync, with no dialog; an asleep one is said so
synced = []
page.route("**/ui/api/devices/*/sync", lambda r: (synced.append(r.request.method), r.fulfill(status=409, content_type="application/json", body=json.dumps({"error": "The tablet is not connected now. It syncs as it wakes."}))))
TOOLS_ROW("Syncing").get_by_role("button", name="Sync now").click()
page.locator(".k-result", has_text="It syncs as it wakes").wait_for(timeout=10000)
check(synced == ["POST"] and page.locator("dialog[open]").count() == 0, "Sync now asks the server once, without a dialog, and says when the tablet is asleep: %s" % synced)
page.unroute("**/ui/api/devices/*/sync")
# Reinstall: asked first, with what the tablet will do, then the patches are written again
patch_calls = []
page.route("**/actions/install-patches*", lambda r: (patch_calls.append((r.request.method, r.request.url)), r.fulfill(status=200, content_type="application/json", body="{}")))
patchrow.get_by_role("button", name="Reinstall").click()
asked = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check("Reinstall rmfakecloud-rs patches?" in asked and "reMarkable UI restarts once" in asked and not any(m == "POST" for m, u in patch_calls), "Reinstall asks first, says the app restarts, and runs nothing when declined: %s" % asked)
page.unroute("**/actions/install-patches*")
# the owner's Rust tools in their place: installed at their own version, with no Reconnect, Update or Install that
# would put the Go proxy or the shell triple-tap over them
original = dict(mine["pieces"])
mine["pieces"].update({"proxy": {"state": "current", "installed": "1.0.0", "pinned": "1.0.0", "tool": "rmfakecloud-proxy-rs"},
                       "tripletap": {"state": "current", "installed": "1.0.0", "pinned": "1.0.0", "tool": "xovi-tripletap-rs", "repair": True},
                       "converter": {"state": "none", "installed": "", "pinned": "1.0"}})
tab = folder("Tools")
tools_text("By rmfakecloud-proxy-rs.")
check(TOOLS_ROW("Cloud proxy").get_by_role("button").count() == 0 and "Version 1.0.0." in TOOLS_ROW("Cloud proxy").text_content() and TOOLS_ROW("Reconnect").get_by_role("button").count() == 0,
      "the Rust proxy shows its own version and no button that would replace it")
check("By " not in TOOLS_ROW("rmTripletap").text_content(), "a server package's row is named after it, with no By line")
check(TOOLS_ROW("rmTripletap").count() == 1 and TOOLS_ROW("rmTripletap").get_by_role("button").count() == 0 and TOOLS_ROW("rmConverter").count() == 1,
      "rmTripletap and rmConverter are Server packages on Tools, the Rust rmTripletap with no button that would replace it")
mine["pieces"] = original
# each extra's settings on the tablet, checked against the token the server keeps: Repair is on that extra's own row,
# offered only when its token is refused
mine["configs"] = {"homecloud": {"state": "ok"}, "rmobsidian": {"state": "ok"}, "rmpaprika": {"state": "refused"}}
# from here on the tablet can take a change now, unless a step says otherwise: an action that the server's queue could
# run then runs on the press, as these steps test (the real server finds no tablet to ask)
def ready_now():
    page.route("**/ui/api/tablets/*/readiness", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"reachable": True, "lastSeen": None, "battery": None, "restarts": {"count": 0, "windowMin": 10, "nextOkAt": None}, "busy": None, "goodTime": True, "reason": "Now is a good time."})))
ready_now()
mine["pieces"].update({"obsidian": {"state": "current", "installed": "1a2b3c4d", "pinned": "1a2b3c4d"}, "paprika": {"state": "current", "installed": "0.4.0", "pinned": "0.4.0"}})
tab = folder("Tools")
tools_text("The tablet's token no longer works.")
check(tmarks("rmfakecloud-rs patches") == ["Connected"] and tmarks("rmPaprika app") == ["Token refused"] and tmarks("rmObsidian patches") == ["Connected"] and TOOLS_ROW("rmObsidian patches").get_by_role("button").count() == 0,
      "a working token says Connected with no button, a refused one Token refused: %s %s" % (tmarks("rmObsidian patches"), tmarks("rmPaprika app")))
repaired = []
page.route("**/actions/repair-config*", lambda r: (repaired.append(r.request.url), r.fulfill(status=200, content_type="application/json", body='{"client": "rmpaprika", "restarted": true, "mods": true}')))
TOOLS_ROW("rmPaprika app").get_by_role("button", name="Repair").click()
page.locator("dialog[open]").get_by_role("button", name="Repair").click()
page.locator(".k-result", has_text="rmPaprika app repaired").wait_for(timeout=10000)
check(len(repaired) == 1 and repaired[0].endswith("client=rmpaprika"), "Repair of a refused token is on that extra's row, asked once, and names its client: %s" % repaired)
shot("tablet-pieces")
page.unroute("**/actions/repair-config*")
mine.pop("configs")
# Install, Remove and Update all, each on the Tools tab: Update all only for installed extras with an update, one
# confirmation naming them and their versions, one restart, and never an extra that is not installed
mine["pieces"].update({"obsidian": {"state": "update", "installed": "1a2b3c4d", "pinned": "5e6f7a8b"}, "paprika": {"state": "none", "installed": "", "pinned": "0.4.0"}})
mine["system"] = {"os": "3.29.1.0", "webui": "false", "converter": "active"}
tab = folder("Tools")
tools_text("1 update for server packages")
check(tmarks("rmPaprika app") == ["Not installed"] and TOOLS_ROW("rmPaprika app").locator(".k-dot.bad").count() == 0 and tbuttons("rmPaprika app") == ["Install"],
      "an extra not installed says so without a fault, with Install on its row")
# a tablet with neither xovi nor Vellum: Extras offers setting mods up, as one row whose button opens the Mods connection
setup = TOOLS_ROW("Mods").get_by_role("link", name="Set up")
check(tmarks("Mods") == ["Not set up"] and setup.get_attribute("href").endswith("/connections/add/mods"), "with no mods on the tablet, Extras has Mods, Not set up, with Set up")
# the extras show their projects' own icons
check(all(tab.locator(".k-row .ri.brand svg[data-brand=%s]" % b).count() == 1 for b in ["rmobsidian", "rmpaprika"]),
      "rmObsidian patches and the rmPaprika app show their repositories' own icons")
check(all(TOOLS_ROW(r).locator(".ri.brand svg[data-brand=%s]" % b).count() == 1 for b, r in [("rmkeepawake", "rmKeepAwake"), ("tailscale", "Tailscale")] if TOOLS_ROW(r).count()),
      "rmKeepAwake and Tailscale show their own icons where their rows are")
check(icons_off() == [], "Server packages' icons are on one column at one size: %s" % icons_off())
# Update all: one confirmation naming each installed extra with an update and its versions, one restart
mine["pieces"]["paprika"] = {"state": "update", "installed": "0.3.0", "pinned": "0.4.0"}
tab = folder("Tools")
tools_text("2 updates for server packages")
pieces_ran = []
page.route("**/actions/install-*", lambda r: (pieces_ran.append(r.request.url.rsplit("/", 1)[1]), r.fulfill(status=200, content_type="application/json", body="{}")))
TOOLS_ROW("2 updates for server packages").get_by_role("button", name="Update all").click()
asked = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Update all").click()
page.locator(".k-result", has_text="Updated rmObsidian patches, rmPaprika app").wait_for(timeout=15000)
check("rmObsidian patches 1a2b3c4d to 5e6f7a8b" in asked and "rmPaprika app 0.3.0 to 0.4.0" in asked and "reMarkable UI restarts once, after the last" in asked,
      "Update all names each installed extra with an update and its versions: %s" % asked)
check(pieces_ran == ["install-obsidian?later=true", "install-paprika"], "one run: each extra but the last written without a restart, the last one restarts once: %s" % pieces_ran)
page.unroute("**/actions/install-*")
# Tailscale: Vellum's runs now, said as its state; Install puts this server's own over it, asked first, with no
# restart of the app; Vellum's is not removed from here
mine["pieces"]["tailscale"] = {"state": "changed", "installed": "Vellum's", "pinned": "1.104.5"}
page.reload()
tab = folder("Tools")
tools_text("Vellum's")
check(tmarks("Tailscale") == ["Vellum's"] and tbuttons("Tailscale") == ["Install"], "a Tailscale the tablet has is recognised, with Install over it: %s %s" % (tmarks("Tailscale"), tbuttons("Tailscale")))
ts_ran = []
page.route("**/actions/install-tailscale*", lambda r: (ts_ran.append(r.request.url.rsplit("/", 1)[1]), r.fulfill(status=200, content_type="application/json", body=json.dumps({"tailscale": {"version": "1.104.5", "running": True, "last": "running"}}))))
TOOLS_ROW("Tailscale").get_by_role("button", name="Install").click()
sheet = page.locator("dialog[open]")
check("No restart. reMarkable UI keeps running." in sheet.inner_text() and "the sign-in the tablet has" in sheet.inner_text() and ts_ran == [],
      "Tailscale's install asks first, keeps the sign-in and restarts nothing: %s" % sheet.inner_text())
sheet.get_by_role("button", name="Install").click()
page.locator(".k-result", has_text="Tailscale installed").wait_for(timeout=10000)
check(len(ts_ran) == 1 and ts_ran[0].startswith("install-tailscale"), "Install runs install-tailscale once: %s" % ts_ran)
page.unroute("**/actions/install-tailscale*")
for k in ("obsidian", "paprika", "tailscale"):
    del mine["pieces"][k]
# Mods is optional: a tablet with neither xovi nor Vellum has no Mods tab, and the tab's address goes to its Overview
check(page.locator(".tablet-tabs a").all_inner_texts() == ["Overview", "Backups", "reMarkable OS", "Tools"],
      "without xovi or Vellum the tablet has no Mods tab: %s" % page.locator(".tablet-tabs a").all_inner_texts())
page.goto(base + "/tablet/" + device + "/mods")
page.locator(".ov-cards").wait_for(timeout=15000)
check(page.url.rstrip("/").endswith("/tablet/" + device) and page.locator(".mods-row").count() == 0, "the Mods tab's address goes to Overview while mods are not set up: %s" % page.url)
mine["system"]["xovi"] = "yes"
page.reload()
page.locator(".tablet-tabs a").nth(3).wait_for(timeout=15000)
check(page.locator(".tablet-tabs a").all_inner_texts() == ["Overview", "Backups", "reMarkable OS", "Tools"], "xovi on the tablet is not enough: the Mods tab waits for the Mods connection")
page.route(re.compile(r"/ui/api/mods$"), lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"added": True, "tablets": []})))
page.reload()
page.locator(".tablet-tabs a").nth(4).wait_for(timeout=15000)
check(page.locator(".tablet-tabs a").all_inner_texts() == ["Overview", "Mods", "Backups", "reMarkable OS", "Tools"], "once the Mods connection is added and xovi is on the tablet, its Mods tab is there")
# with the Mods tab, Tools shows the Server packages and their states, and their buttons are in Mods
mine["pieces"]["converter"] = {"state": "none", "installed": "", "pinned": "1.0"}
tab = folder("Tools")
tools_text("Install, update and remove")
check(TOOLS_ROW("rmConverter").count() == 1 and tbuttons("rmConverter") == [] and TOOLS_ROW("Install, update and remove").get_by_role("link", name="Open Mods").count() == 1,
      "with the Mods tab, Tools shows the Server packages without their buttons, and opens Mods for them: %s" % tbuttons("rmConverter"))
del mine["pieces"]["converter"]
page.unroute(re.compile(r"/ui/api/mods$"))
del mine["system"]
# a row of the reMarkable OS tab by its title, as the kit draws it
krow = lambda title: page.locator(".tablet-section .k-row", has=page.locator(".t").filter(has_text=re.compile("^%s$" % re.escape(title))))
# the tablet's two partitions, as cards: Partition A and Partition B, one Running and one Standby
slot = lambda label: page.locator(".tablet-section .sw-slot[aria-label='%s']" % label)
folder("reMarkable OS")
slot("Running partition").wait_for(timeout=15000)
check(slot("Running partition").locator(".v").inner_text() == "3.29.1.0", "before its system is read, reMarkable OS says what runs now")
# a software update since: not tested, and templates fetched before may have changed
mine.update({"version": "3.30.0.1", "fits": False, "tested": False, "patchesFor": "3.29", "templatesStale": True, "fontsStale": False})
mine["pieces"]["patches"] = {"state": "none", "installed": "", "pinned": "66f8b58b"}
mine["tries"] = {"patches": {"version": "3.30.0.1", "worked": False}}
tab = folder("Tools")
tools_text("The reMarkable UI patches are tested on 3.29.")
check(TOOLS_ROW("Reconnect").get_by_role("button", name="Reconnect").count() == 1, "on software not tested only the interface patches wait for Install anyway; the rest runs")
patches = TOOLS_ROW("rmfakecloud-rs patches")
check(patches.get_by_role("button").count() == 0, "while Install anyway is off, the patches wait on software they were not tested on, with no button")
# Install anyway, once the server offers it
mine["anyway"] = True
folder("Tools")
tools_text("The reMarkable UI patches are tested on 3.29.")
check(patches.get_by_text("Did not work on 3.30.0.1: put back.").count() == 1, "a trial that was put back is remembered in the row")
patches.get_by_role("button", name="Install anyway").click()
dialog = page.locator("dialog[open]")
dialog.get_by_text("The entry may not appear, or the interface may not start").wait_for(timeout=5000)
check("reMarkable UI restarts once" in dialog.inner_text(), "Install anyway says what the tablet will do")
shot("anyway")
dialog.get_by_role("button", name="Cancel").click()
mine["tries"] = {"patches": {"version": "3.30.0.1", "worked": True}}
mine["pieces"]["patches"] = {"state": "current", "installed": "66f8b58b", "pinned": "66f8b58b"}
page.reload()
tools_text("Worked on this tablet on 3.30.0.1.")
# safe to do now: the line under the name says it in short, with the server's sentence on hover, for each answer
ready_base = {"reachable": True, "lastSeen": None, "battery": None, "restarts": {"count": 0, "windowMin": 10, "nextOkAt": None}, "busy": None, "goodTime": True, "reason": "Now is a good time: the tablet answers and nothing else runs on it."}
ready_cases = [
    ({"battery": {"percent": 82, "charging": False}}, "ok", ["Ready", "battery 82%"]),
    ({"busy": {"what": "a backup"}, "goodTime": False, "reason": "Not now: a backup runs on the tablet. Changes wait until it ends."}, "busy", ["A backup runs", "changes wait until it ends"]),
    ({"reachable": False, "goodTime": False, "reason": "Not now: the tablet is asleep or off the network. Wake it, then try again."}, "away", ["Asleep or away", "changes wait until it is back"]),
    ({"restarts": {"count": 3, "windowMin": 10, "nextOkAt": "2030-01-01T14:32:00Z"}, "goodTime": False, "reason": "Not now for anything that restarts the interface: it was started 3 times in the last 10 minutes. It is free again in 4 minutes."}, "warn", ["Restarted 3 times in 10 minutes", "restarts wait until"]),
]
for extra, mood, words in ready_cases:
    ready_body = json.dumps({**ready_base, **extra})
    page.route("**/ui/api/tablets/*/readiness", lambda r: r.fulfill(status=200, content_type="application/json", body=ready_body))
    page.reload()
    hint_line = page.locator(".tablet-hint")
    hint_line.wait_for(timeout=15000)
    said = hint_line.inner_text()
    check(hint_line.get_attribute("data-mood") == mood and all(w in said for w in words) and hint_line.get_attribute("title") == {**ready_base, **extra}["reason"],
          "the tablet's head says whether now is a good time (%s): %s" % (mood, said))
    page.unroute("**/ui/api/tablets/*/readiness")
    ready_now()
page.reload()
mine.update({"version": "3.29.1.0", "fits": True, "tested": True, "anyway": False, "templatesStale": False, "templatesFetched": True})
mine.pop("tries")
# the tablet's system, read by Check link, shown read only but for its buttons
mine["system"] = {"os": "3.29.1.0", "active": "/dev/mmcblk0p3", "next": "/dev/mmcblk0p3", "pending": "0", "autoupdate": "on", "engine": "active", "mods": "yes", "xovi": "yes", "xoviversion": "0.3.3-r3", "qrr": "yes", "qrrversion": "19.0.1-r1", "appload": "no", "hashtab": "yes", "vellum": "yes", "vellumversion": "0.3.3-r0", "vellumos": "3.29.1.0", "hashtabos": "3.29.1.0"}
front()
check(page.locator("button.ob-nav").count() == 0 and page.locator("[data-need]").count() == 0 and page.locator(".tablet-head").get_by_role("button", name="Read the tablet now").count() == 1
      and page.get_by_role("button", name="Check link").count() == 0, "a current link needs nothing; the head has a small button to read the tablet now")
shot("tablet")
# what happened: the server's own record of the link, newest first under a day; Show older reads the page before the
# oldest shown, with its `at` as `before`
happened = page.locator(".what-happened")
happened.wait_for(timeout=15000)
check(happened.locator(".k-tl li.ev").count() > 0 or "Nothing yet" in happened.inner_text(),
      "the Log shows the server's events, or that there are none yet: %s" % happened.inner_text()[:200])
older_asks = []
def answer_events(r):
    q = r.request.url
    older_asks.append(q)
    if "before=" in q:
        return r.fulfill(status=200, content_type="application/json", body='[{"at": "2020-01-02T09:14:00Z", "kind": "sync", "title": "An older sync, from 2020", "cause": "They changed on the tablet.", "mood": "ok"}]')
    first = [{"at": "2026-01-01T12:00:%02dZ" % (i % 60), "kind": "sync", "title": "Synced %d documents" % i, "cause": "A test.", "mood": "ok"} for i in range(50)]
    r.fulfill(status=200, content_type="application/json", body=json.dumps(first))
page.route("**/ui/api/tablets/*/events*", answer_events)
page.reload()
happened.locator(".k-tl li.ev").first.wait_for(timeout=15000)
check(happened.locator(".k-tl li.ev").count() == 50 and "Synced 49 documents" in happened.inner_text(), "the Log lists a page of 50 events")
happened.get_by_role("button", name="Show older").click()
# a title no event of the first page has, so the wait ends only once the older page is shown
happened.get_by_text("An older sync, from 2020", exact=True).wait_for(timeout=10000)
happened.get_by_role("button", name="Show older").wait_for(state="detached", timeout=10000)
check(any("before=2026-01-01T12%3A00%3A49Z" in q for q in older_asks) and happened.get_by_role("button", name="Show older").count() == 0
      and "2020" in happened.locator(".k-tl li.day").last.inner_text(),
      "Show older asks for the events before the oldest shown, labels their day with its year, and goes once none are left: %s" % older_asks)
page.unroute("**/ui/api/tablets/*/events*")
# Upgrades: a card with what the tablet can update, pressed as a whole for Update everything; its dialog lists every
# step of the plan, read-only, with reMarkable OS left to its own press; the press runs that plan by its id and the
# card says how the run ended
plan = {"id": "p1a2b3", "notes": [], "breaks": [], "steps": [
    {"kind": "backup", "title": "Back up the tablet", "ownPress": False},
    {"kind": "mods", "title": "Update 1 package", "packages": [{"verb": "upgrade", "name": "appload", "from": "0.5", "to": "0.6"}], "ownPress": False},
    {"kind": "extra", "action": "install-patches", "title": "Update Patches", "from": "1", "to": "2", "ownPress": False},
    {"kind": "software", "title": "Install software 3.30.0.1 (512 MB)", "from": "3.29.1.0", "to": "3.30.0.1", "ownPress": True}]}
plan_asks = []
plan_run = {"fail": False}


def answer_plan(r):
    plan_asks.append((r.request.method, r.request.url))
    if r.request.method == "POST":
        return r.fulfill(status=202, content_type="application/json", body=json.dumps({"run": None}))
    run = None
    if any(m == "POST" for m, _ in plan_asks) and not plan_run.get("lost"):
        last = "failed" if plan_run["fail"] else "done"
        run = {"planId": plan["id"], "ended": True, "steps": [["Back up the tablet", "done", "Backed up."], ["Update 1 package", "done", "Updated."],
               ["Update Patches", last, "the tablet does not answer" if plan_run["fail"] else "Updated."], [plan["steps"][3]["title"], "pressed", ""]]}
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"plan": plan, "run": run}))


page.route("**/ui/api/tablets/*/update-plan**", answer_plan)
page.reload()
updates = page.locator(".ov-cards .k-tile[aria-label=Upgrades]")
updates.locator("button.card-press").wait_for(timeout=15000)
check("1 package, 1 extra, reMarkable OS 3.30.0.1 on its own press" in updates.inner_text() and updates.locator(".btn").count() == 0,
      "the Upgrades card says what the tablet can update, with no button inside: %s" % updates.inner_text())
updates.locator("button.card-press").click()
dialog = page.locator("dialog[open]")
lines = dialog.locator(".k-plan li").evaluate_all("els => els.map(e => Array.from(e.children).map(c => c.textContent).join(' '))")
check(lines == ["Back up The tablet's documents and settings, first", "Update appload 0.5 → 0.6", "Update Patches 1 → 2",
                "Not here Install software 3.30.0.1 (512 MB): its own press on the reMarkable OS tab"]
      and "Its app may stop and start again while Vellum works, and restarts once at the end" in dialog.inner_text() and dialog.get_by_role("link", name="reMarkable OS").count() == 1
      and dialog.locator("input[type=checkbox]").count() == 0,
      "its dialog lists each step read-only, says the restart and leaves the software to its own tab: %s" % lines)
dialog.get_by_role("button", name="Update everything").click()
updates.get_by_text("Updated").wait_for(timeout=15000)
posts = [u for m, u in plan_asks if m == "POST"]
check(posts == [posts[0]] and posts[0].endswith("/update-plan/p1a2b3/run") and "3 steps done" in updates.inner_text(),
      "the press runs that plan by its id once, and its result says how it ended: %s" % posts)
plan_asks.clear()
plan_run["fail"] = True
page.reload()
updates.locator("button.card-press").click()
page.locator("dialog[open]").get_by_role("button", name="Update everything").click()
updates.locator(".k-result.failed").wait_for(timeout=15000)
check("Update Patches: the tablet does not answer" in updates.inner_text() and updates.get_by_role("button", name="Try again").count() == 1,
      "a run that stopped says which step failed and why: %s" % updates.inner_text())
# a run the server lost (it restarted mid-run) ends the wait and says so, instead of showing its step for good
plan_asks.clear()
plan_run["lost"] = True
page.reload()
updates.locator("button.card-press").click()
page.locator("dialog[open]").get_by_role("button", name="Update everything").click()
updates.locator(".k-result.failed").wait_for(timeout=45000)
check("the server lost the run" in updates.inner_text(), "a run the server lost says so: %s" % updates.inner_text())
page.unroute("**/ui/api/tablets/*/update-plan**", answer_plan)
page.reload()
# the health check is under Tools, not on the Overview
page.locator(".ov-cards .k-tile[aria-label=Upgrades]").wait_for(timeout=15000)
check(page.locator(".tablet-overview .tablet-health").count() == 0, "the Overview does not repeat the health check")
folder("Tools")
page.locator(".tablet-health").wait_for(timeout=15000)
# under the tablet's tabs the tab says where you are: no trail and no Back, as in the prototype; on a phone all five tabs
# fit the screen
check(page.locator(".crumbs").count() == 0 and page.locator("button.ob-back").count() == 0 and page.locator("h1.sr-only", has_text="Tools").count() == 1,
      "a tab of the tablet has no trail and no Back, and still names itself to a screen reader")
page.set_viewport_size({"width": 375, "height": 812})
page.wait_for_timeout(300)
tab_edge = page.evaluate("() => Math.max(...[...document.querySelectorAll('.tablet-tabs a')].map((a) => a.getBoundingClientRect().right))")
check(tab_edge <= 375, "at 375 px the five tabs fit the screen: the last ends at %s px" % tab_edge)
page.set_viewport_size({"width": 320, "height": 700})
page.wait_for_timeout(300)
tab_edge_320 = page.evaluate("() => Math.max(...[...document.querySelectorAll('.tablet-tabs a')].map((a) => a.getBoundingClientRect().right))")
check(tab_edge_320 <= 320, "at 320 px, the smallest phones, the five tabs still fit: the last ends at %s px" % tab_edge_320)
page.set_viewport_size({"width": 1280, "height": 800})
# in a list every state sits in one column at the right edge and every row's buttons end at one line left of it, on the
# row's middle
page.wait_for_timeout(300)
lines = page.evaluate("""() => [...document.querySelectorAll('.tools-tab .k-group')].map((g) => {
  const at = (sel) => [...g.querySelectorAll(':scope > .k-row > ' + sel)].map((e) => e.getBoundingClientRect());
  const row = (e) => e.closest('.k-row').getBoundingClientRect();
  const mid = (sel) => [...g.querySelectorAll(':scope > .k-row > ' + sel)].map((e) => Math.abs((e.getBoundingClientRect().top + e.getBoundingClientRect().bottom) / 2 - (row(e).top + row(e).bottom) / 2));
  return { st: [...new Set(at('.m').map((r) => Math.round(r.right)))], x: [...new Set(at('.x').map((r) => Math.round(r.right)))], off: Math.max(0, ...mid('.x'), ...mid('.m')) };
})""")
check(all(len(g["st"]) <= 1 and len(g["x"]) <= 1 and g["off"] <= 2 for g in lines) and any(g["st"] for g in lines),
      "Tools' states line up at one right edge per list, its buttons at one line left of them, all centred: %s" % lines)
# the health check: one press reads the tablet and changes nothing on it; a tablet busy with another action says so and
# is not asked again by itself; each problem's fix opens the folder whose row asks for it, and runs nothing
health_asks = []


def answer_health(r):
    health_asks.append(r.request.method)
    if len(health_asks) == 1:
        r.fulfill(status=409, content_type="application/json", body=json.dumps({"error": "another action runs on this tablet now: wait for it to finish"}))
        return
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"checkedAt": "2026-12-18T12:00:00Z", "problems": [
        {"id": "proxy-changed", "title": "The cloud proxy was changed on the tablet", "cause": "Its files are not the ones this server installed.", "fix": {"action": "reapply", "label": "Reconnect"}},
        {"id": "unreachable", "title": "The tablet does not answer", "cause": "Wake it, then check again.", "fix": None}]}))


page.route("**/ui/api/tablets/*/health", answer_health)
health = page.locator(".tablet-health")
health.get_by_role("button", name="Check now").click()
health.locator(".k-result.failed").wait_for(timeout=10000)
page.wait_for_timeout(1500)
check("another action runs" in health.locator(".k-result.failed").inner_text() and health_asks == ["POST"], "a busy tablet's health check says so and is not asked again by itself")
health.get_by_role("button", name="Check now").click()
health.get_by_role("button", name="Reconnect").wait_for(timeout=10000)
check(health.locator(".k-row").count() == 3 and health.get_by_role("button").count() == 2, "the health check lists each problem, with a button only where there is a fix")
health.get_by_role("button", name="Reconnect").click()
page.wait_for_timeout(800)
check(page.locator("dialog[open]").count() == 0 and health_asks == ["POST", "POST"] and page.locator("#tools-link").count() == 1 and page.url.endswith("/tools"),
      "a health fix goes to the row that asks for it, and runs nothing: %s" % page.url)
page.unroute("**/ui/api/tablets/*/health")
tab = folder("Tools")
check(tmarks("reMarkable UI") == ["Running"] and tmarks("Mods") == ["Running"] and tmarks("Hashtable") == ["Matches"]
      and all(TOOLS_ROW(n).locator(".s").count() == 0 for n in ["reMarkable UI", "Mods", "Hashtable"]),
      "When something is off names the rows as reManager does, each with one state word and no line under it while all is well")
check("AppLoad" not in tab.inner_text(), "what the tablet does not have is not shown")
# a tablet that can not take an action now: Restart's dialog says why and queues exactly the restart on the server,
# confirmed by its dialog, with Cancel after; the mod installer's removal queues what its tick says
waits = []
def answer_queue(r):
    waits.append((r.request.method, r.request.url.split("/ui/api/tablets/")[1], r.request.post_data_json if r.request.method == "POST" else None))
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"id": "q1"} if r.request.method == "POST" else {}))
page.route("**/ui/api/tablets/*/readiness", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({**ready_base, "reachable": False, "goodTime": False, "reason": "Not now: the tablet is asleep or off the network. Wake it, then try again."})))
page.route("**/ui/api/tablets/*/queue**", answer_queue)
page.reload()
tab = folder("Tools")
TOOLS_ROW("reMarkable UI").get_by_role("button", name="Restart").click()
asked = page.locator("dialog[open]")
asked.get_by_role("button", name="Run when it is back").click()
TOOLS_ROW("reMarkable UI").get_by_role("button", name="Cancel").wait_for(timeout=10000)
check(waits[:1] == [("POST", device + "/queue", {"action": "restart", "args": {"confirmed": "restart"}, "when": "back"})],
      "with the tablet away, Restart's dialog queues exactly the restart, confirmed by the dialog: %s" % waits)
TOOLS_ROW("reMarkable UI").get_by_role("button", name="Cancel").click()
page.wait_for_timeout(500)
check(waits[-1][:2] == ("DELETE", device + "/queue/q1"), "Cancel takes the waiting restart off: %s" % waits[-1:])
TOOLS_ROW("Vellum").get_by_role("button", name="Uninstall").click()
page.locator("dialog[open]").get_by_role("button", name="Run when it is back").click()
TOOLS_ROW("Vellum").get_by_role("button", name="Cancel").wait_for(timeout=10000)
check(waits[-1] == ("POST", device + "/queue", {"action": "vellum-uninstall", "args": {"confirmed": "vellum-uninstall"}, "when": "back"}),
      "unticked, the mod installer's removal queues Vellum only: %s" % waits[-1:])
TOOLS_ROW("Vellum").get_by_role("button", name="Cancel").click()
TOOLS_ROW("Vellum").get_by_role("button", name="Uninstall").wait_for(timeout=10000)
TOOLS_ROW("Vellum").get_by_role("button", name="Uninstall").click()
asked = page.locator("dialog[open]")
asked.get_by_role("checkbox", name="Remove the mods too").click()
asked.get_by_role("button", name="Run when it is back").click()
page.wait_for_timeout(800)
check(waits[-1] == ("POST", device + "/queue", {"action": "vellum-uninstall-all", "args": {"confirmed": "vellum-uninstall-all"}, "when": "back"}),
      "ticked, it queues Vellum and its mods: %s" % waits[-1:])
page.unroute("**/ui/api/tablets/*/queue**")
page.unroute("**/ui/api/tablets/*/readiness")
ready_now()
page.reload()
tab = folder("Tools")
# Restart its app: asked first, since every start counts against the tablet's limit
restarts = []
page.route("**/actions/restart", lambda r: (restarts.append(r.request.method), r.fulfill(status=200, content_type="application/json", body='{"mods": true}')))
TOOLS_ROW("reMarkable UI").get_by_role("button", name="Restart").click()
asked = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check(asked.startswith("Restart reMarkable UI?") and "The screen goes blank for about 20 seconds." in asked and restarts == [], "Restart asks first, its dialog named as its row and button, says what the tablet does, and does nothing when declined: %s" % asked)
TOOLS_ROW("reMarkable UI").get_by_role("button", name="Restart").click()
page.locator("dialog[open]").get_by_role("button", name="Restart").click()
page.locator(".k-result", has_text="reMarkable UI restarted").wait_for(timeout=10000)
check(restarts == ["POST"], "confirmed, Restart runs the link's restart once: %s" % restarts)
page.unroute("**/actions/restart")
# xovi's Run without, Rebuild and the sleep screen: each asked first; a tool's output shows in a dialog
acted = []
def answer_act(r):
    acted.append((r.request.method, r.request.url.split("/tablets/")[1]))
    body = {"code": 0, "output": "[qtrb] hashtab saved", "mods": True} if "rebuild-hashtable" in r.request.url else {"running": True, "set": True, "mods": True}
    r.fulfill(status=200, content_type="application/json", body=json.dumps(body))
page.route("**/actions/stock-start", answer_act)
page.route("**/actions/rebuild-hashtable", answer_act)
page.route("**/actions/sleep-screen-reset", answer_act)
page.route("**/sleep-screen", answer_act)
TOOLS_ROW("Mods").get_by_role("button", name="Stop").click()
asked = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Stop").click()
page.locator(".k-result", has_text="Mods stopped").wait_for(timeout=10000)
check(asked.startswith("Stop mods?") and "until its next restart" in asked and acted[-1] == ("POST", device + "/actions/stock-start"), "Stop asks Stop mods? first, then starts reMarkable UI without the mods: %s" % acted)
TOOLS_ROW("Hashtable").get_by_role("button", name="Rebuild").click()
asked = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Rebuild").click()
page.locator("dialog[open]").get_by_label("Output").wait_for(timeout=10000)
check("passcode" in asked and "[qtrb] hashtab saved" in page.locator("dialog[open]").inner_text(), "Rebuild says the tablet asks for its passcode, then shows what the tool printed")
page.locator("dialog[open]").get_by_role("button", name="Close").click()
png = b"\x89PNG\r\n\x1a\n" + b"made up picture"
# the picture is chosen in its own folder, open, as a person would see it
open_folder("On the tablet")
tab.get_by_label("Sleep screen picture").set_input_files(files=[{"name": "sleep.png", "mimeType": "image/png", "buffer": png}])
asked = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Choose").click()
page.locator(".k-result", has_text="Sleep screen set").wait_for(timeout=10000)
check("sleep.png" in asked and "reMarkable UI restarts once" in asked and acted[-1] == ("PUT", device + "/sleep-screen"), "Change sends the PNG once confirmed: %s" % acted)
check(tmarks("Sleep screen") == ["Custom"] and tbuttons("Sleep screen")[:1] == ["Reset"], "a picture set: the state word Custom, and Reset: %s %s" % (tmarks("Sleep screen"), tbuttons("Sleep screen")))
n = len(acted)
TOOLS_ROW("Sleep screen").get_by_role("button", name="Reset").click()
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check(len(acted) == n, "Reset asks first, and does nothing when declined")
TOOLS_ROW("Sleep screen").get_by_role("button", name="Reset").click()
page.locator("dialog[open]").get_by_role("button", name="Reset").click()
TOOLS_ROW("Sleep screen").locator(".k-status", has_text="Default").wait_for(timeout=10000)
check(acted[-1] == ("POST", device + "/actions/sleep-screen-reset") and tmarks("Sleep screen") == ["Default"] and "Reset" not in tbuttons("Sleep screen"),
      "Reset puts the tablet's own back: the state word Default, and only Choose: %s %s" % (acted[-1:], tbuttons("Sleep screen")))
# one grid for every Tools row: the state words start in one column, and a row with no state word ends its buttons
# and switches at the row's right edge, in line with the arrow of the folder's head
open_folder("On the tablet")
edges = page.evaluate("""() => { const g = document.querySelector('.tools-tab .k-foldg.open');
  const inner = (el) => Math.round(el.getBoundingClientRect().right - parseFloat(getComputedStyle(el).paddingRight));
  return [inner(g.querySelector(':scope > .k-foldg-head')), ...[...g.querySelectorAll(':scope > .k-foldg-rows > .k-row')].map((r) => {
    const x = r.querySelector(':scope > .x'), m = r.querySelector(':scope > .m');
    return [m ? null : Math.round(x.getBoundingClientRect().right), m ? Math.round(m.getBoundingClientRect().left) : null]; })]; }""")
last_ends = {e[0] for e in edges[1:] if e[0] is not None}
starts = {e[1] for e in edges[1:] if e[1] is not None}
check(last_ends == {edges[0]} and len(starts) <= 1, "On the tablet: a row's controls end flush at its right edge, under the head's arrow, and the state words start at one line: %s" % edges)
for r in ["**/actions/stock-start", "**/actions/rebuild-hashtable", "**/actions/sleep-screen-reset", "**/sleep-screen"]:
    page.unroute(r)
shot("tablet-interface")
# Manage, Unpair of a linked tablet: its confirmation says the tablet is told and its interface restarts once
unpairs = []
page.route("**/ui/api/devices/*", lambda r: (unpairs.append(r.request.url), r.fulfill(status=500, body="{}")) if r.request.method == "DELETE" else r.fallback())
asked = remove_pick("Unpair", folder("Manage")).inner_text()
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check("The tablet is told now" in asked and "reMarkable UI restarts once" in asked and unpairs == [], "a linked tablet's Unpair says reMarkable UI restarts once, and Cancel unpairs nothing: %s" % asked)
page.unroute("**/ui/api/devices/*")
# Tools, When something is off: set up the mods' system files again, collect for a bug report, and remove the mod
# installer, whose button names what goes
tab = folder("Tools")
check(all(TOOLS_ROW(n).count() == 1 for n in ["System partition mods", "xovi-extensions", "Vellum", "Check OS"]), "When something is off has each tool where the tablet has the mods")
check(FOLDERS() == ["Link to this server", "Server packages", "On the tablet", "When something is off", "This tablet"], "the Tools tab's five folders, in order: %s" % FOLDERS())
# Check OS says Supported or Not supported yet for each mod, as the Overview card says it for the OS
page.route("**/ui/api/mods/tablets/*/check-os/*", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"os": "3.30.0.1", "now": "3.29.1.0", "rows": [
    {"name": "demo", "installed": "1.0", "state": "works", "version": "", "why": ""}, {"name": "other", "installed": "1.0", "state": "none", "version": "", "why": ""}]})))
TOOLS_ROW("Check OS").get_by_role("button", name="Check").click()
sheet = page.locator("dialog[open]")
sheet.get_by_label("reMarkable OS version").fill("3.30.0.1")
sheet.get_by_role("button", name="Check", exact=True).click()
sheet.locator(".tools-checked").wait_for(timeout=15000)
checked = sheet.locator(".tools-checked").inner_text()
check("Supported" in checked and "Not supported yet" in checked and "Works" not in checked and "Does not work" not in checked, "Check OS says Supported and Not supported yet: %s" % checked)
sheet.get_by_role("button", name="Close").first.click()
page.unroute("**/ui/api/mods/tablets/*/check-os/*")
removed = []
page.route("**/actions/vellum-uninstall*", lambda r: (removed.append(r.request.url.split("/actions/")[1]), r.fulfill(status=200, content_type="application/json", body=json.dumps({"code": 0, "output": "removed"}))))
# what removing Vellum takes with it, named from the packages it installed: their programs live in its folder
vellum_tab = re.compile(r"/ui/api/mods/tablets/[^/?]+(\?.*)?$")
mods_added = re.compile(r"/ui/api/mods$")
page.route(mods_added, lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"added": True, "tablets": []})))
page.route(vellum_tab, lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"rows": [
    {"name": "tailscale", "installed": "1.104.5-r1"}, {"name": "xovi", "installed": "0.3.3-r3"}, {"name": "appload", "installed": ""},
    {"name": "homecloud-converter", "title": "Convert", "installed": "1.0", "source": "homecloud"}]})))
TOOLS_ROW("Vellum").get_by_role("button", name="Uninstall").click()
sheet = page.locator("dialog[open]")
sheet.get_by_text("tailscale, xovi").wait_for(timeout=15000)
check(sheet.get_by_role("button", name="Remove Vellum", exact=True).count() == 1 and "No restart." in sheet.inner_text(), "the mods stay unless chosen, and then nothing restarts")
check("the program of every package it installed there: tailscale, xovi. Those stop working" in sheet.inner_text() and "Only Vellum goes" not in sheet.inner_text(),
      "removing Vellum says its packages' programs go with it, and names them: %s" % sheet.inner_text())
sheet.get_by_role("checkbox", name="Remove the mods too").click()
check(sheet.get_by_role("button", name="Remove Vellum and its mods").count() == 1 and "reMarkable UI restarts once" in sheet.inner_text(), "with the mods, the button says they go too, and the line says the app restarts")
sheet.get_by_role("button", name="Cancel").click()
check(removed == [], "Cancel removes nothing")
TOOLS_ROW("Vellum").get_by_role("button", name="Uninstall").click()
check(page.locator("dialog[open]").get_by_role("button", name="Remove Vellum", exact=True).count() == 1, "opened again, the mods stay unless chosen again")
page.locator("dialog[open]").get_by_role("checkbox", name="Remove the mods too").click()
page.locator("dialog[open]").get_by_role("button", name="Remove Vellum and its mods").click()
page.locator("dialog[open]").get_by_label("Output").wait_for(timeout=10000)
check(removed == ["vellum-uninstall-all?confirmed=vellum-uninstall-all"], "confirmed, the request names the action again: %s" % removed)
page.locator("dialog[open]").get_by_role("button", name="Close").click()
page.unroute("**/actions/vellum-uninstall*")
page.unroute(vellum_tab)
page.unroute(mods_added)
# a tablet without Vellum: Install, asked first with what it brings back, then vellum-install once, confirmed
mine["system"]["vellum"] = "no"
tab = folder("Tools")
installs = []
page.route("**/actions/vellum-install*", lambda r: (installs.append(r.request.url.split("/actions/")[1]), r.fulfill(status=200, content_type="application/json", body=json.dumps({"code": 0, "output": "installed"}))))
check(tmarks("Vellum") == ["Not installed"] and tbuttons("Vellum") == ["Install"], "without Vellum, its row says Not installed, with Install: %s" % tbuttons("Vellum"))
TOOLS_ROW("Vellum").get_by_role("button", name="Install").click()
sheet = page.locator("dialog[open]")
check("No restart. The tablet's app keeps running." in sheet.inner_text() and "installs no mods" in sheet.inner_text() and installs == [],
      "Install Vellum asks first, and says it installs no mods and nothing restarts: %s" % sheet.inner_text())
sheet.get_by_role("button", name="Install Vellum").click()
page.locator("dialog[open]").get_by_label("Output").wait_for(timeout=10000)
check(installs == ["vellum-install?confirmed=vellum-install"], "confirmed, vellum-install runs once and names itself again: %s" % installs)
page.locator("dialog[open]").get_by_role("button", name="Close").click()
page.unroute("**/actions/vellum-install*")
mine["system"]["vellum"] = "yes"
# the health check heads the Tools tab too; a fix there brings its own row into view and runs nothing
healthy = []
page.route("**/ui/api/tablets/*/health", lambda r: (healthy.append(r.request.method), r.fulfill(status=200, content_type="application/json", body=json.dumps({"checkedAt": "2026-12-18T10:00:00Z", "problems": [
    {"id": "hashtable-old", "title": "The hash table is for other software", "cause": "It was built for 3.28.0.1; the tablet runs 3.29.1.0.", "fix": {"action": "rebuild-hashtable", "label": "Rebuild"}}]}))))
tab = folder("Tools")
check(tab.locator(".tablet-health, .k-foldg").first.evaluate("e => e.classList.contains('tablet-health')"), "the Tools tab opens on the health check")
tab.locator(".tablet-health").get_by_role("button", name="Check now").click()
fixes = tab.locator(".tablet-health").get_by_role("button", name="Rebuild")
fixes.wait_for(timeout=10000)
fixes.click()
page.wait_for_timeout(800)
check(page.locator("dialog[open]").count() == 0 and healthy == ["POST"] and page.locator("#tools-off").evaluate("e => { const r = e.getBoundingClientRect(); return r.top >= 0 && r.top < innerHeight; }")
      and page.locator("#tools-off > .k-foldg-head").get_attribute("aria-expanded") == "true",
      "a health fix on the Tools tab opens its folder, brings it into view and runs nothing: %s" % healthy)
page.unroute("**/ui/api/tablets/*/health")
shot("tablet-tools")
# on a phone, 375 px: every row fits, nothing runs off the side
page.set_viewport_size({"width": 375, "height": 812})
tab = folder("Tools")
TOOLS_ROW("Vellum").wait_for(timeout=15000)
check(all(h.bounding_box()["height"] < 100 for h in page.locator(".k-foldg-head").all()), "at 375 px each closed folder is still one line, with its state")
wide = page.evaluate("() => [document.documentElement.scrollWidth, ...[...document.querySelectorAll('.tools-tab .k-row')].map((r) => Math.ceil(r.getBoundingClientRect().right))].filter((w) => w > 375)")
check(wide == [], "at 375 px the Tools tab fits the screen: %s" % wide)
shot("tablet-tools-375")
page.set_viewport_size({"width": 1280, "height": 800})
osgroup = folder("reMarkable OS")
upd = krow("Install updates by itself")
upd.wait_for(timeout=15000)
check(upd.locator(".k-status").inner_text().strip() == "On" and upd.get_by_role("button", name="Turn off").count() == 1 and osgroup.get_by_role("switch").count() == 0,
      "reMarkable OS says automatic updates are on, with Turn off as a button: a change that restarts is never a switch")
# Turn off: only on this press, once confirmed with what the tablet will do; the request names the action again
asked_updates = []
held_updates = []
page.route("**/actions/updates-*", lambda r: (asked_updates.append(r.request.url), held_updates.append(r)))
upd.get_by_role("button", name="Turn off").click()
confirm_text = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check(asked_updates == [] and "Restarts its app once" in confirm_text and "copy of its settings" in confirm_text, "Turn off asks first, saying the app restarts and a copy is kept; declined, nothing is sent: %s" % confirm_text)
upd.get_by_role("button", name="Turn off").click()
page.locator("dialog[open]").get_by_role("button", name="Turn off").click()
upd.get_by_text("Changing the setting").first.wait_for(timeout=15000)
check(len(asked_updates) == 1 and asked_updates[0].endswith("/actions/updates-off?confirmed=updates-off"), "confirmed, its progress shows in place while the tablet works: %s" % asked_updates)
shot("tablet-os")
mine["system"].update({"autoupdate": "off", "engine": "inactive"})
held_updates[0].fulfill(status=200, content_type="application/json", body=json.dumps({"autoupdate": "off", "engine": "inactive", "backup": "/home/root/.homecloud/backup/xochitl.conf.x", "restarted": True, "mods": True}))
upd.get_by_text("It waits for you to install updates").wait_for(timeout=15000)
upd.locator(".k-status", has_text="Off").wait_for(timeout=15000)
# a failure says what failed, and offers Try again
held_updates.clear()
page.reload()
krow("Install updates by itself").get_by_role("button", name="Turn on").click()
page.locator("dialog[open]").get_by_role("button", name="Turn on").click()
page.wait_for_timeout(300)
held_updates[0].fulfill(status=502, content_type="application/json", body=json.dumps({"error": "the tablet is not reachable"}))
krow("Install updates by itself").get_by_text("Could not turn on: the tablet is not reachable").wait_for(timeout=15000)
check(krow("Install updates by itself").get_by_role("button", name="Try again").count() == 1, "a failure says why and offers Try again")
page.unroute("**/actions/updates-*")
mine["system"].update({"autoupdate": "on", "engine": "active"})
# Tools, Settings: one setting at a time, secrets hidden, each change asked first; or put back from a copy
conf_calls = []
conf_read = {"sections": [{"name": "General", "settings": [{"key": "WebInterfaceEnabled", "value": "false"}, {"key": "SleepTimeout", "value": "1200"}, {"key": "DeveloperPassword", "hidden": True}]}],
             "copies": ["xochitl.conf.20261217T170202Z.1762", "xochitl.conf.20261217T165439Z.92184"]}
def answer_conf(r):
    conf_calls.append((r.request.method, r.request.url, r.request.post_data))
    body = conf_read if r.request.method == "GET" else {"backup": "xochitl.conf.x", "restarted": True, "mods": True}
    r.fulfill(status=200, content_type="application/json", body=json.dumps(body))
page.route("**/ui/api/tablets/*/config**", answer_conf)
tools = folder("Tools")
TOOLS_ROW("Configuration").get_by_role("button", name="Open").click()
sheet = page.locator("dialog[open]")
sheet.get_by_label("Find a setting").wait_for(timeout=15000)
general = sheet.get_by_label("General", exact=True)
check(general.get_by_text("Hidden").count() == 1 and general.locator("li", has_text="DeveloperPassword").get_by_role("button").count() == 0 and general.get_by_role("switch", name="WebInterfaceEnabled").count() == 1,
      "Settings lists each section with its values; a secret says Hidden and has no control; on or off is a switch")
shot("tablet-settings")
sheet.get_by_label("Find a setting").fill("language")
check(sheet.get_by_text("No setting matches.").count() == 1, "the search narrows the list")
sheet.get_by_label("Find a setting").fill("")
general.get_by_role("switch", name="WebInterfaceEnabled").click()
confirm_text = page.locator("dialog[open]").last.inner_text()
page.locator("dialog[open]").last.get_by_role("button", name="Set").click()
page.get_by_text("WebInterfaceEnabled set").wait_for(timeout=15000)
puts = [c for c in conf_calls if c[0] == "PUT"]
check("reMarkable UI restarts" in confirm_text and "copy" in confirm_text and len(puts) == 1 and json.loads(puts[0][2]) == {"section": "General", "key": "WebInterfaceEnabled", "value": "true"},
      "a switch asks first, saying reMarkable UI restarts and a copy is kept, then sends that one setting: %s" % puts)
general.locator("li", has_text="SleepTimeout").get_by_role("button", name="Change").click()
check(sheet.get_by_label("Value", exact=True).input_value() == "1200" and sheet.get_by_role("button", name="Set", exact=True).is_disabled(), "Change opens the value in place; Set waits for a change")
sheet.get_by_label("Value", exact=True).fill("600")
sheet.get_by_role("button", name="Set", exact=True).click()
page.locator("dialog[open]").last.get_by_role("button", name="Set").click()
page.get_by_text("SleepTimeout set").wait_for(timeout=15000)
puts = [c for c in conf_calls if c[0] == "PUT"]
check(len(puts) == 2 and json.loads(puts[1][2]) == {"section": "General", "key": "SleepTimeout", "value": "600"}, "a value is set the same way: %s" % puts[1:])
check(sheet.get_by_role("combobox").count() == 0 and sheet.locator("button.ob-nav", has_text="Earlier settings").count() == 1 and "2 kept" in sheet.locator("button.ob-nav", has_text="Earlier settings").inner_text(),
      "Earlier settings is a folder row that says how many copies are kept, no drop-down")
sheet.locator("button.ob-nav", has_text="Earlier settings").click()
copies_list = sheet.get_by_label("Earlier settings", exact=True)
copies_list.wait_for(timeout=5000)
check(copies_list.locator("li").count() == 2 and copies_list.get_by_role("button", name="Restore").count() == 2, "it opens to the dated copies, each with its own Restore")
copies_list.locator("li").nth(1).get_by_role("button", name="Restore").click()
confirm_text = page.locator("dialog[open]").last.inner_text()
page.locator("dialog[open]").last.get_by_role("button", name="Restore").click()
page.get_by_text("Settings restored").wait_for(timeout=15000)
posts = [c for c in conf_calls if c[0] == "POST"]
check("Replaces all" in confirm_text and len(posts) == 1 and json.loads(posts[0][2]) == {"copy": "xochitl.conf.20261217T165439Z.92184"},
      "Put back asks first and puts back the copy of that row: %s" % posts)
sheet.get_by_role("button", name="Back", exact=True).click()
sheet.get_by_label("Find a setting").wait_for(timeout=5000)
sheet.get_by_role("button", name="Close").click()
page.unroute("**/ui/api/tablets/*/config**")
# Backups: made on a press and followed in place; restored only on a press, with its dialog, named again in the request
backups = {"backups": [], "job": None}
backup_calls = []
def answer_backups(r):
    backup_calls.append((r.request.method, r.request.url))
    if r.request.method == "POST" and r.request.url.endswith("/backups"):
        backups["job"] = {"kind": "backup", "done": 0, "total": 0, "started": "2026-12-17T18:00:00Z", "ended": "", "error": "",
                          "step": 1, "steps": 3, "stepName": "Reaching the tablet", "cancellable": True, "files": 0}
    elif r.request.method == "POST" and r.request.url.endswith("/backups/cancel"):
        backups["job"] = dict(backups["job"], ended="failed", error="cancelled", cancellable=False)
    elif r.request.method == "POST" and "/backups/upload?" in r.request.url:
        backups["backups"] = [{"name": "20261217T180000Z.tar", "size": 104857600}, {"name": "20261201T000000Z.tar", "size": 1048576}]
    elif r.request.method == "POST" and "/restore?confirmed=restore" in r.request.url:
        restores = sum(1 for m, u in backup_calls if m == "POST" and "/restore?confirmed=restore" in u)
        backups["job"] = {"kind": "restore", "done": 52428800, "total": 104857600, "started": "2026-12-17T18:1%d:00Z" % restores, "ended": "", "error": "",
                          "step": 3, "steps": 4, "stepName": "Sending the backup", "cancellable": True, "files": 0}
    elif r.request.method == "DELETE":
        backups["backups"] = []
    r.fulfill(status=200, content_type="application/json", body=json.dumps(backups))
page.route("**/ui/api/tablets/*/backups**", answer_backups)
# what a restore replaced, listed from the tablet and brought back only once confirmed (Undo restore)
replaced_calls = []
swap_pending = [True]
# the first list is refused as the tablet is busy with another read, as when its page opens and reads it
replaced_busy = [1]
def answer_replaced(r):
    replaced_calls.append((r.request.method, r.request.url))
    if r.request.method == "GET" and replaced_busy[0] > 0:
        replaced_busy[0] -= 1
        r.fulfill(status=409, content_type="application/json", body=json.dumps({"error": "a read of the tablet runs now", "reach": "busy"}))
        return
    if r.request.url.endswith("/replaced/finish"):
        swap_pending[0] = False
        body = {"finished": True}
    elif r.request.method == "GET":
        body = {"replaced": [{"name": "20261217T170000Z.42", "documents": 3, "size": 2097152}], "pending": swap_pending[0]}
    else:
        body = {"complete": True, "mods": "yes", "replaced": "20261217T190000Z.43"}
    r.fulfill(status=200, content_type="application/json", body=json.dumps(body))
page.route("**/ui/api/tablets/*/replaced**", answer_replaced)
# with the Mods connection added
page.route(re.compile(r"/ui/api/mods$"), lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"added": True, "tablets": []})))
front()
# the tabs once drawn, not the page's first paint
page.locator(".tablet-tabs a").nth(4).wait_for(timeout=15000)
check(page.locator(".tablet-tabs a").all_inner_texts() == ["Overview", "Mods", "Backups", "reMarkable OS", "Tools"], "a linked tablet has five tabs: %s" % page.locator(".tablet-tabs a").all_inner_texts())
page.unroute(re.compile(r"/ui/api/mods$"))
bk = folder("Backups")
check(page.locator(".tablet-tabs a.on").inner_text() == "Backups", "backups have a tab of their own")
bk.get_by_text("No backup yet").wait_for(timeout=15000)
bk.get_by_text("No backups yet").wait_for(timeout=15000)
check(bk.get_by_role("button", name="Restore", exact=True).count() == 0, "with no backup kept there is only Back up now and Load")
# Back up now changes nothing on the tablet: no dialog, its progress where the button was
bk.get_by_role("button", name="Back up now").click()
bk_progress = bk.locator(".k-progress")
bk_progress.locator(".top", has_text="Reaching the tablet").wait_for(timeout=15000)
check(bk_progress.locator(".k-bar.indet").count() == 1 and page.locator("dialog[open]").count() == 0,
      "held at its first step, the backup names it with a bar that moves without a figure, and asked nothing")
backups["job"] = dict(backups["job"], done=52428800, total=104857600, step=2, stepName="Receiving the documents")
bk_progress.locator(".top", has_text="Receiving the documents").wait_for(timeout=15000)
bk_progress.locator(".detail", has_text="50 MB of about 100 MB").wait_for(timeout=15000)
check(bk_progress.locator(".pct").inner_text() == "50%" and bk_progress.locator(".k-steps li.now").inner_text() == "Receiving the documents"
      and bk.get_by_role("button", name="Cancel").count() == 1, "once bytes move it says how far, which step, and offers Cancel")
# at 375 px nothing scrolls sideways and the progress takes the width
page.set_viewport_size({"width": 375, "height": 800})
page.wait_for_timeout(300)
bk_wide = page.evaluate("document.documentElement.scrollWidth <= window.innerWidth")
bk_box, bk_page = bk_progress.bounding_box(), bk.bounding_box()
check(bk_wide and bk_box["width"] > bk_page["width"] * 0.8, "at 375 px the page does not scroll sideways and the progress fills it: %s %s" % (bk_box, bk_page))
page.set_viewport_size({"width": 1280, "height": 800})
backups.update({"backups": [{"name": "20261217T180000Z.tar", "size": 104857600}], "job": dict(backups["job"], done=104857600, step=3, files=120, ended="20261217T180000Z.tar")})
bk_result = bk.locator(".k-result").first
bk_result.wait_for(timeout=15000)
page.wait_for_timeout(2500)
check(re.match(r"Backed up .+120 files · 100 MB · checked", " ".join(bk_result.inner_text().split())) is not None,
      "how it ended stays where it ran, read after read: %r" % bk_result.inner_text())
# the first list of what restores replaced was refused as busy: it is asked again, and shows with no reload
bk.get_by_text("Before restore", exact=True).wait_for(timeout=15000)
check(replaced_busy[0] == 0 and sum(1 for m, u in replaced_calls if m == "GET") >= 2,
      "a list refused while the tablet is busy is asked again and shows without a reload: %s" % replaced_calls)
# a restore cut off (a battery gone flat) is said at the top, and finished on a press that says reMarkable UI restarts
page.reload()
bk = page.locator(".tablet-section")
bk.locator(".k-notice", has_text="Restore did not finish").wait_for(timeout=15000)
bk.locator(".k-notice").get_by_role("button", name="Finish restore").click()
bk_dialog = page.locator("dialog[open]")
check("Restarts reMarkable UI" in bk_dialog.inner_text() and "Finish restore?" in bk_dialog.inner_text(), "finishing a restore says what the tablet will do")
bk_dialog.get_by_role("button", name="Finish restore").click()
page.get_by_text("Restore finished").first.wait_for(timeout=15000)
check(any(m == "POST" and u.endswith("/replaced/finish") for m, u in replaced_calls), "a restore that was cut off is finished on a press: %s" % replaced_calls)
# what a restore replaced is listed under Before restore, with its count, and brought back only once confirmed
check(bk.get_by_text("Before restore", exact=True).count() == 1 and bk.get_by_text("Tablet backup", exact=True).count() == 1
      and bk.get_by_text("Replaced by a put back").count() == 0, "Backups names its lists Tablet backup and Before restore")
bk_taken = bk.locator(".k-row", has_text="3 documents")
check(re.search(r"kept until \w", bk_taken.inner_text()) is not None and "in case" not in bk_taken.inner_text(),
      "a row before restore is its count with one state: when, size, kept until: %s" % bk_taken.inner_text())
bk_taken.get_by_role("button", name="Undo restore").click()
bk_text = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Undo restore").click()
page.get_by_text("Restore undone").first.wait_for(timeout=15000)
check("can be undone too" in bk_text and "Restarts reMarkable UI" in bk_text and any(m == "POST" and u.endswith("/replaced/20261217T170000Z.42/restore?confirmed=restore") for m, u in replaced_calls),
      "undone only once confirmed, saying reMarkable UI restarts: %s" % replaced_calls)
# a kept backup: its size, Restore, Download and Delete
bk_row = bk.locator(".k-row", has_text="100 MB")
check(bk_row.get_by_role("button", name="Restore", exact=True).count() == 1 and bk_row.get_by_role("button", name=re.compile("^Download ")).count() == 1
      and bk_row.get_by_role("button", name=re.compile("^Delete ")).count() == 1, "a kept backup lists its size with Restore, Download and Delete")
# Delete can not be undone: it waits for its tick, and nothing is sent while it is unticked
bk_row.get_by_role("button", name=re.compile("^Delete ")).click()
bk_dialog = page.locator("dialog[open]")
check(bk_dialog.get_by_role("checkbox", name="Delete this backup for good").count() == 1 and bk_dialog.get_by_role("button", name="Delete", exact=True).is_disabled()
      and not any(m == "DELETE" for m, u in backup_calls), "deleting a backup waits for the tick")
bk_dialog.get_by_role("button", name="Cancel").click()
bk_row.get_by_role("button", name=re.compile("^Download ")).click()
bk_text = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check("cloud token" in bk_text and "developer password" in bk_text, "a download asks first, naming the cloud token and the developer password it holds")
# Restore asks with what the tablet will do, Cancel first; only the dialog's press sends it
bk_row.get_by_role("button", name="Restore", exact=True).click()
bk_dialog = page.locator("dialog[open]")
bk_text = bk_dialog.inner_text()
check(page.evaluate("document.activeElement.textContent") == "Cancel", "a restore's dialog opens with Cancel focused")
bk_dialog.get_by_role("button", name="Cancel").click()
check("go back to that day" in bk_text and "Restarts reMarkable UI" in bk_text and not any(m == "POST" and "/restore" in u for m, u in backup_calls),
      "Restore asks first, saying what goes back and that reMarkable UI restarts")
bk_row.get_by_role("button", name="Restore", exact=True).click()
page.locator("dialog[open]").get_by_role("button", name="Restore", exact=True).click()
bk_progress = bk.locator(".k-progress")
bk_progress.locator(".top", has_text="Sending the backup").wait_for(timeout=15000)
check(any(m == "POST" and u.endswith("/backups/20261217T180000Z.tar/restore?confirmed=restore") for m, u in backup_calls) and bk_progress.locator(".pct").inner_text() == "63%",
      "confirmed, the restore names itself again and shows how far it is in place: %s" % backup_calls)
bk.get_by_role("button", name="Cancel").click()
bk.get_by_text("Restore did not finish: cancelled").wait_for(timeout=15000)
check(any(m == "POST" and u.endswith("/backups/cancel") for m, u in backup_calls), "Cancel stops a restore still being sent: %s" % backup_calls)
bk.get_by_role("button", name="Try again").click()
page.locator("dialog[open]").get_by_role("button", name="Restore", exact=True).click()
bk.locator(".k-progress .top", has_text="Sending the backup").wait_for(timeout=15000)
backups["job"] = dict(backups["job"], done=104857600, step=4, stepName="Swapping the documents in", cancellable=False, files=38)
bk.locator(".k-progress .top", has_text="Swapping the documents in").wait_for(timeout=15000)
check(bk.get_by_role("button", name="Cancel").count() == 0, "a restore the tablet has whole is not cancelled")
backups["job"] = dict(backups["job"], ended="restored")
bk.locator(".k-result", has_text="Restored the backup of").wait_for(timeout=15000)
check("38 files" in bk.locator(".k-result", has_text="Restored the backup of").inner_text(), "a restore ends with its result in place")
# a backup downloaded before is loaded back, checked, and listed
page.locator('input[type=file][aria-label="Backup file"]').set_input_files({"name": "tablet-20261201T000000Z.tar", "mimeType": "application/x-tar", "buffer": b"x" * 1024})
bk_loaded = bk.locator(".k-result", has_text="Backup loaded")
bk_loaded.wait_for(timeout=15000)
check(any(m == "POST" and u.endswith("/backups/upload?file=tablet-20261201T000000Z.tar") for m, u in backup_calls) and "1.0 MB · checked" in bk_loaded.inner_text()
      and bk.locator(".k-row", has_text="1.0 MB").count() == 1, "Load sends the file with its name, says it is checked, and lists it: %s" % backup_calls)
# a backup from before a reset (another host key): listed with a note, restored only with the line about the reset ticked
backups["backups"][1]["otherTablet"] = True
page.reload()
bk = page.locator(".tablet-section")
bk_old = bk.locator(".k-row", has_text="made before this tablet was reset or replaced")
bk_old.wait_for(timeout=15000)
bk_old.get_by_role("button", name="Restore", exact=True).click()
bk_dialog = page.locator("dialog[open]")
check("reset or replaced" in bk_dialog.inner_text(), "restoring it names the reset")
# a tick left in a dialog that was closed does not carry over to the next one
bk_dialog.get_by_role("checkbox").check()
bk_dialog.get_by_role("button", name="Cancel").click()
bk_old.get_by_role("button", name="Restore", exact=True).click()
bk_dialog = page.locator("dialog[open]")
check(not bk_dialog.get_by_role("checkbox").is_checked(), "the line about the reset starts unticked each time the dialog opens")
# unticked, Restore waits for it
check(bk_dialog.get_by_role("button", name="Restore", exact=True).is_disabled() and not any("tablet=other" in u for m, u in backup_calls),
      "Restore waits for the line about the reset, and nothing is sent")
page.locator("dialog[open]").get_by_role("checkbox").check()
page.locator("dialog[open]").get_by_role("button", name="Restore", exact=True).click()
page.wait_for_timeout(500)
check(any(m == "POST" and u.endswith("/backups/20261201T000000Z.tar/restore?confirmed=restore&tablet=other") for m, u in backup_calls),
      "ticked, the restore names the other tablet: %s" % backup_calls)
page.unroute("**/ui/api/tablets/*/backups**")
page.unroute("**/ui/api/tablets/*/replaced**")
# Files: any folder listed, any file downloaded; changes only under /home/root, deletes asked first
file_calls = []
def answer_files(r):
    file_calls.append((r.request.method, r.request.url, r.request.post_data_buffer))
    path = urllib.parse.parse_qs(urllib.parse.urlparse(r.request.url).query).get("path", [""])[0]
    items = [{"name": "notes", "kind": "folder", "size": 4096, "modified": 0}, {"name": "a.txt", "kind": "file", "size": 2048, "modified": 0}, {"name": "id.key", "kind": "file", "size": 100, "modified": 0, "holds": "kept"}, {"name": "config.qml", "kind": "file", "size": 900, "modified": 0, "holds": "token"}] if path.startswith("/home") else [{"name": "home", "kind": "folder", "size": 4096, "modified": 0}]
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"path": path, "items": items} if r.request.method == "GET" else {"size": 5}))
page.route("**/ui/api/tablets/*/files**", answer_files)
tools = folder("Tools")
TOOLS_ROW("File Browser").get_by_role("button", name="Open").click()
sheet = page.locator("dialog[open]")
sheet.get_by_text("a.txt").wait_for(timeout=15000)
download = sheet.get_by_role("link", name="Download").first
keyrow = sheet.locator("li", has=page.locator("strong", has_text="id.key"))
check(keyrow.get_by_role("link", name="Download").count() == 0 and "Kept back" in keyrow.inner_text(), "a key file is kept back: no Download")
sheet.locator("li", has=page.locator("strong", has_text="config.qml")).get_by_role("link", name="Download").click()
token_text = page.locator("dialog[open]").last.inner_text()
page.locator("dialog[open]").last.get_by_role("button", name="Cancel").click()
check("cloud token" in token_text, "a file that holds a cloud token asks first, naming the risk")
check("2 KB" in sheet.inner_text() and download.get_attribute("href").endswith("/files/download?path=%2Fhome%2Froot%2Fa.txt") and sheet.get_by_role("button", name="Upload").is_enabled(),
      "Files opens in /home/root, folders first, with a download for each file and Upload")
sheet.locator("li", has=page.locator("strong", has_text="a.txt")).get_by_role("button", name="Delete").click()
confirm_text = page.locator("dialog[open]").last.inner_text()
page.locator("dialog[open]").last.get_by_role("button", name="Delete").click()
page.get_by_text("a.txt deleted").wait_for(timeout=15000)
check("cannot be undone" in confirm_text and any(m == "DELETE" and u.endswith("/files?path=%2Fhome%2Froot%2Fa.txt") for m, u, _ in file_calls), "Delete asks first, then deletes that file")
sheet.get_by_label("File to upload").set_input_files({"name": "up.txt", "mimeType": "text/plain", "buffer": b"hello"})
page.get_by_text("up.txt is on").wait_for(timeout=15000)
check(any(m == "PUT" and u.endswith("/files?path=%2Fhome%2Froot%2Fup.txt") and b == b"hello" for m, u, b in file_calls), "an upload goes into the folder shown, as it is")
# a name that is there already: asked first, and replaced only once confirmed
sheet.get_by_label("File to upload").set_input_files({"name": "id.key", "mimeType": "text/plain", "buffer": b"new"})
replace_text = page.locator("dialog[open]").last.inner_text()
page.locator("dialog[open]").last.get_by_role("button", name="Cancel").click()
page.wait_for_timeout(300)
check("Replace id.key?" in replace_text and not any(m == "PUT" and "id.key" in u for m, u, _ in file_calls), "an upload over a file of that name asks first")
sheet.get_by_label("File to upload").set_input_files({"name": "id.key", "mimeType": "text/plain", "buffer": b"new"})
page.locator("dialog[open]").last.get_by_role("button", name="Replace").click()
page.get_by_text("id.key is on").wait_for(timeout=15000)
check(any(m == "PUT" and u.endswith("/files?path=%2Fhome%2Froot%2Fid.key&replace=yes") for m, u, _ in file_calls), "confirmed, the upload says it replaces")
sheet.locator(".file-path").get_by_role("button", name="/").first.click()
sheet.get_by_role("button", name="home/").wait_for(timeout=15000)
check(sheet.get_by_role("button", name="Upload").is_disabled() and "Read only here" in sheet.inner_text() and sheet.get_by_role("button", name="Delete").count() == 0, "outside /home/root it is read only, and says so")
sheet.get_by_role("button", name="Close").click()
page.unroute("**/ui/api/tablets/*/files**")
# reMarkable OS: Partition A and Partition B, a newer version with one Install press, its progress in place with
# Cancel until the tablet has it, and Reboot as a press of its own. Install, a switch (a press on the standby card) and
# Reboot run only on a press, each with its own dialog saying what the tablet will do; the request names the action
# again.
os_calls = []
slots = {"os": "3.29.1.0", "running": 3, "next": 3, "other": 2, "pending": False, "install": "none", "job": None, "bootable": [3], "switch": "supported", "versions": {"3": "3.29.1.0"}}
def answer_os(r):
    url = r.request.url
    os_calls.append((r.request.method, url))
    if "/os/check/" in url:
        body = {"slot": 2, "sound": True, "fsck": "ok", "version": "3.28.0.2"}
    elif "/os/switch/" in url:
        slots["next"] = int(url.split("/os/switch/")[1].split("?")[0])
        body = {"next": slots["next"]}
    elif url.endswith("/os/images"):
        body = {"model": "chiappa", "host": "images.example.com", "images": [
            {"version": "3.30.0.1", "size": 524288000, "older": False, "confirm": None},
            {"version": "3.29.1.0", "size": 524288000, "older": False, "confirm": None},
            {"version": "3.29.0.9", "size": 524288000, "older": True, "confirm": "3.29.0.9 chiappa images.example.com"}]}
    elif url.endswith("/os/install"):
        os_calls.append(("BODY", r.request.post_data))
        slots["job"] = {"kind": "os-install", "done": 262144000, "total": 524288000, "ended": "", "error": "", "step": 1, "steps": 3, "step_name": "download", "cancellable": True}
        body = {"version": json.loads(r.request.post_data)["version"]}
    elif url.endswith("/os/install/cancel"):
        slots["job"] = dict(slots["job"], ended="cancelled", cancellable=False)
        body = {"cancelled": True}
    elif "/os/reboot" in url:
        body = {"restarting": True}
    elif "/os/image" in url:
        slots["install"] = "running"
        body = {"version": "3.30.0.1"}
    elif url.endswith("/os/done"):
        # as the server does: the slot the install wrote, with the version it holds, is remembered
        slots.update({"install": "none", "pending": True, "next": 2, "versions": {"2": "3.28.0.2", "3": "3.29.1.0"}})
        body = {"worked": True, "pending": True, "log": ["Software updated"]}
    else:
        body = slots
    r.fulfill(status=200, content_type="application/json", body=json.dumps(body))
# whether the installed mods work on a version, as Mods answers it: demo does not on 3.30
def answer_fit(r):
    version = r.request.url.rsplit("/", 1)[1]
    state = "none" if version == "3.30.0.1" else "works"
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"os": version, "now": "3.29.1.0", "rows": [{"name": "demo", "installed": "1.0", "state": state, "version": "", "why": ""}]}))
page.route("**/ui/api/mods/tablets/*/check-os/*", answer_fit)
# grey rows in the shape of what is coming, while the first read waits
held = []
def answer_slow(r):
    if held is not None and r.request.url.endswith("/os"):
        held.append(r)
        return
    answer_os(r)
page.unroute("**/ui/api/tablets/*/os**")
page.route("**/ui/api/tablets/*/os**", answer_slow)
page.reload()
osgroup = folder("reMarkable OS")
osgroup.get_by_role("status", name="Reading the tablet").wait_for(timeout=15000)
waiting, held = held, None
for r in waiting:
    answer_os(r)
dialog = lambda: page.locator("dialog[open]").last
# slot 2 is Partition A, the standby one here; slot 3, Partition B, runs
way = slot("Partition A")
now_card = slot("Partition B")
# whether the mods work comes from its own request after the versions show: wait for it, not the first paint
now_card.get_by_text("Compatible").wait_for(timeout=15000)
check([c.get_attribute("aria-label") for c in osgroup.locator(".sw-slot").all()] == ["Partition A", "Partition B"]
      and now_card.locator(".v").inner_text() == "3.29.1.0" and "Running" in now_card.inner_text() and "Standby" in way.inner_text() and "Not read" in way.inner_text()
      and way.locator("button.card-press").count() == 1 and now_card.locator("button").count() == 0 and osgroup.get_by_role("button", name="Switch back").count() == 0,
      "Partition A and B as cards, Running and Standby, each with its version and compatibility; the standby card is the switch, with no button of its own: %s" % osgroup.inner_text())
# as the prototype draws them: side by side at half a screen, one above the other on a phone
for width, side in ((800, True), (375, False)):
    page.set_viewport_size({"width": width, "height": 800})
    page.wait_for_timeout(200)
    a, b = now_card.bounding_box(), way.bounding_box()
    check((abs(a["y"] - b["y"]) < 2) == side and page.evaluate("document.documentElement.scrollWidth") <= width,
          "at %d px the two partitions are %s, and nothing runs off the side" % (width, "side by side" if side else "one above the other"))
page.set_viewport_size({"width": 1280, "height": 800})
# the standby partition is checked first, and a sound one never seen running here, nor installed here, is not started
way.locator("button.card-press").click()
dialog().get_by_role("button", name="Switch").click()
way.get_by_text("was not seen running here").wait_for(timeout=15000)
check(any("/os/check/2" in u for m, u in os_calls) and not any("/os/switch/" in u for m, u in os_calls) and way.get_by_role("button", name="Try again").count() == 1,
      "a standby partition not seen working is checked, then not switched to, and the failure stays in its card with Try again")
# a model whose bootloader the link does not know: its standby card is no press
slots["switch"] = "unsupported"
page.reload()
way.get_by_text("Standby").wait_for(timeout=15000)
page.wait_for_timeout(300)
check(way.get_by_role("button").count() == 0, "a model the link can not check offers no switch")
slots["switch"] = "supported"
slots["bootable"] = [2, 3]
page.reload()
way.locator("button.card-press").click()
switch_text = dialog().inner_text()
dialog().get_by_role("button", name="Switch").click()
way.locator(".sw-head", has_text="Starts next").wait_for(timeout=15000)
check("Switch to Partition A?" in switch_text and "Nothing restarts now" in switch_text and "No restart now" in switch_text and any(u.endswith("/os/switch/2?confirmed=os-switch") for m, u in os_calls),
      "a press on the standby card asks first, says nothing restarts now, and is sent confirmed: %s %s" % (switch_text, os_calls))
# while a reboot waits: Reboot is offered, a newer version is not, and a press on the running card undoes the switch
krow("Reboot into the standby partition").wait_for(timeout=15000)
check(osgroup.get_by_text("Newer version").count() == 0 and "Starts next" in way.inner_text() and now_card.locator("button.card-press").count() == 1,
      "a waiting reboot hides the newer version, and the running card offers staying")
now_card.locator("button.card-press").click()
dialog().get_by_role("button", name="Stay").click()
way.locator("button.card-press").wait_for(timeout=15000)
check(any(u.endswith("/os/switch/3?confirmed=os-switch") for m, u in os_calls), "Stay sets what runs now to start next again: %s" % os_calls)
page.reload()
# the newest version, with whether the mods work on it
newest = krow("3.30.0.1")
newest.get_by_text("0 of 1 mods work on it").wait_for(timeout=15000)
check("500 MB" in newest.inner_text() and "0 of 1 mods work on it" in newest.inner_text(), "the newer version says its size and how many mods work on it: %s" % newest.inner_text())
# one dialog says what it does and what the tablet will do; Cancel sends nothing
newest.get_by_role("button", name="Install").click()
first = dialog().inner_text()
check(dialog().get_by_role("button", name="Install anyway").count() == 1, "a version the mods do not work on is installed anyway, by that name")
dialog().get_by_role("button", name="Cancel").click()
page.wait_for_timeout(300)
check(all(w in first for w in ["Install 3.30.0.1?", "next to 3.29.1.0", "images.example.com", "1 of your mods do not work on it yet: demo", "Keeps working while it installs", "no restart"])
      and not any(m == "BODY" for m, u in os_calls), "the dialog says what installing does and sends nothing when cancelled: %s" % first)
# another version, from the fold: an older one says so, and is sent with the server's words
osgroup.get_by_text("Choose a version").click()
osgroup.get_by_role("button", name="Version").click()
page.get_by_role("option", name=re.compile("^3.29.0.9")).click()
osgroup.locator("details").get_by_role("button", name="Install", exact=True).click()
second = dialog().inner_text()
dialog().get_by_role("button", name="Install the older version").click()
page.wait_for_timeout(500)
sent = [json.loads(u) for m, u in os_calls if m == "BODY"]
check("older than 3.29.1.0" in second and sent == [{"version": "3.29.0.9", "confirm": "3.29.0.9 chiappa images.example.com", "confirmed": "os-install"}],
      "an older version says so, and the press is sent with its words: %s" % sent)
# progress in place: the download is the first half; Cancel stops it until the tablet has it
osgroup.get_by_text("Downloading from reMarkable").first.wait_for(timeout=15000)
check("25%" in osgroup.locator(".k-progress").inner_text(), "half the download is a quarter of the install: %s" % osgroup.locator(".k-progress").inner_text())
osgroup.get_by_role("button", name="Cancel").click()
osgroup.get_by_text("The last install was cancelled before the tablet had it.").wait_for(timeout=15000)
check(any(m == "POST" and u.endswith("/os/install/cancel") for m, u in os_calls), "Cancel stops it: %s" % os_calls)
slots["job"] = {"kind": "os-install", "done": 524288000, "total": 524288000, "ended": "", "error": "", "step": 2, "steps": 3, "step_name": "send", "cancellable": False}
page.reload()
osgroup.get_by_text("Sending to the tablet").first.wait_for(timeout=15000)
check(osgroup.get_by_role("button", name="Cancel").count() == 0, "no Cancel once the tablet has it")
slots.update({"job": dict(slots["job"], ended="started"), "install": "running"})
page.reload()
osgroup.locator(".k-steps li.now", has_text="Writing to standby").wait_for(timeout=15000)
# ended: read once, then Reboot, a press of its own
slots["install"] = "done"
page.get_by_text("is ready. Reboot to start it.").wait_for(timeout=15000)
slots["job"] = None
krow("Reboot into 3.28.0.2").get_by_role("button", name="Reboot").click()
reboot_text = dialog().inner_text()
dialog().get_by_role("button", name="Reboot").click()
page.wait_for_timeout(500)
check(any(u.endswith("/os/done") for m, u in os_calls) and "Reboot" in reboot_text and "goes back to 3.29.1.0 by itself" in reboot_text and "Reconnect" in reboot_text
      and any(m == "POST" and u.endswith("/os/reboot/2?confirmed=os-reboot") for m, u in os_calls),
      "an install that ended is read once, and Reboot asks first, saying what the tablet will do, and is sent confirmed: %s" % reboot_text)
# when the tablet can not take it now, the dialog says why and offers nothing to run later
slots.update({"pending": False, "next": 3, "install": "none", "job": None, "battery": {"percent": 39, "charging": False}, "heldBy": "a backup"})
page.reload()
osgroup.get_by_text("A backup runs on").wait_for(timeout=15000)
krow("3.30.0.1").get_by_role("button", name="Install").click()
held_text = dialog().inner_text()
check("A backup runs on it now" in held_text and "runs only on a press" in held_text and dialog().get_by_role("button", name="Close").count() == 1
      and dialog().get_by_role("button", name=re.compile("Install|Run")).count() == 0,
      "a held tablet is named in the dialog, which offers only Close: %s" % held_text)
dialog().get_by_role("button", name="Close").click()
slots["heldBy"] = "a read of the slots"
page.reload()
krow("3.30.0.1").get_by_role("button", name="Install").click()
dialog().get_by_text("Its battery is at 39%").wait_for(timeout=15000)
battery_text = dialog().inner_text()
check("Its battery is at 39%. Plug in the charger" in battery_text and osgroup.get_by_text("wait until it ends").count() == 0,
      "a low battery is said in the dialog; a read of the tablet is not shown as holding it: %s" % battery_text)
dialog().get_by_role("button", name="Close").click()
slots["battery"] = {"percent": 76, "charging": True}
page.reload()
krow("3.30.0.1").get_by_text("Battery 76%, charging.").wait_for(timeout=15000)
del slots["heldBy"], slots["battery"]
# From a file: only a reMarkable image's name; an older one says so and is sent only once confirmed
page.reload()
osgroup.get_by_text("Choose a version").click()
osgroup.get_by_label("reMarkable OS image").set_input_files({"name": "update.swu", "mimeType": "application/octet-stream", "buffer": b"x"})
page.get_by_text("is not a reMarkable image").wait_for(timeout=15000)
osgroup.get_by_label("reMarkable OS image").set_input_files({"name": "remarkable-production-image-3.29.0.9-chiappa-public.swu", "mimeType": "application/octet-stream", "buffer": b"image"})
osgroup.get_by_role("button", name="Install 3.29.0.9").click()
older_text = dialog().inner_text()
dialog().get_by_role("button", name="Cancel").click()
check("older than 3.29.1.0" in older_text and not any(m == "PUT" for m, u in os_calls), "an older image says so, and is not sent when declined: %s" % older_text)
osgroup.get_by_label("reMarkable OS image").set_input_files({"name": "remarkable-production-image-3.30.0.1-chiappa-public.swu", "mimeType": "application/octet-stream", "buffer": b"image"})
osgroup.get_by_role("button", name="Install 3.30.0.1").click()
file_text = dialog().inner_text()
dialog().get_by_role("button", name="Install anyway").click()
osgroup.get_by_text("Writing to standby").first.wait_for(timeout=15000)
check("from your computer" in file_text and "downgrade" not in "".join(u for m, u in os_calls) and any(m == "PUT" and "/os/image?name=remarkable-production-image-3.30.0.1-chiappa-public.swu&confirmed=os-install" in u for m, u in os_calls),
      "an image is installed only once confirmed, and sent with its name: %s" % os_calls)
page.unroute("**/ui/api/tablets/*/os**")
page.unroute("**/ui/api/mods/tablets/*/check-os/*")
# Over Tailscale: asked first, saying what it starts; then the server says the address it reaches
tailnet_calls = []
def answer_tailnet(r):
    tailnet_calls.append(r.request.url)
    mine["tailnet"] = r.request.url.endswith("/on")
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"on": mine["tailnet"], "running": True, "address": "100.100.1.2:2222", "reached": True}))
page.route("**/ui/api/tablets/*/tailnet/*", answer_tailnet)
manage = folder("Manage")
managerow = lambda name: manage.locator(".k-row", has=page.locator(".t").filter(has_text=re.compile("^%s$" % name)))
check(manage.get_by_label("The tablet's key").count() == 0, "no key in Details before a key is pinned")
mine["fingerprint"] = "SHA256:CHANGE_ME"
manage = folder("Manage")
manage.locator("details.k-fold summary", has_text="Details").click()
manage.get_by_label("The tablet's key").wait_for(timeout=15000)
check(manage.get_by_label("The tablet's key").inner_text().strip() == "SHA256:CHANGE_ME" and "Copyrights and licenses" in manage.locator("details.k-fold").inner_text(), "Manage's Details show the pinned key's fingerprint, and where to compare it on the tablet")
# link keys on the tablet this server does not know: one row, Remove asks first and names what stays
check(managerow("Other link keys").count() == 0, "no row while the tablet holds no other link key")
drops = []
def answer_drop(r):
    drops.append(r.request.method)
    mine["otherKeys"] = 0
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"removed": 2}))
page.route("**/ui/api/tablets/*/other-keys/drop", answer_drop)
mine["otherKeys"] = 2
manage = folder("Manage")
managerow("Other link keys").wait_for(timeout=15000)
check(managerow("Other link keys").locator(".k-status").inner_text().strip() == "2 unknown", "Manage says how many link keys the server does not know, in one word")
managerow("Other link keys").get_by_role("button", name="Remove").click()
asked = page.locator("dialog[open]").inner_text()
check(drops == [] and "own key and every other key stay" in asked and "must link it again" in asked, "Remove asks first, saying what stays and what another server loses: %s" % asked)
page.locator("dialog[open]").get_by_role("button", name="Remove").click()
page.get_by_text("2 link keys removed").first.wait_for(timeout=15000)
check(drops == ["POST"], "Remove runs once confirmed: %s" % drops)
managerow("Other link keys").wait_for(state="detached", timeout=15000)
page.unroute("**/ui/api/tablets/*/other-keys/drop")
# a tablet with no Tailscale at all: Over Tailscale installs this server's own first, asked first with the words of
# Server packages, and offers nothing else (no Remove: that stays on Server packages)
ts_ran = []
def answer_ts(r):
    ts_ran.append(r.request.method + " " + r.request.url.rsplit("/", 1)[1])
    mine["system"] = dict(mine.get("system") or {}, tailscale="up")
    mine["pieces"]["tailscale"] = {"state": "current", "installed": "1.90.0", "pinned": "1.90.0"}
    r.fulfill(status=200, content_type="application/json", body="{}")
page.route("**/ui/api/tablets/*/actions/install-tailscale*", answer_ts)
had_system = dict(mine.get("system") or {})
mine["system"] = dict(had_system, tailscale="none")
mine["pieces"]["tailscale"] = {"state": "none", "pinned": "1.90.0"}
manage = folder("Manage")
managerow("Over Tailscale").get_by_role("button", name="Install").wait_for(timeout=15000)
ts_row = managerow("Over Tailscale").inner_text()
check("Not installed" in ts_row and managerow("Over Tailscale").get_by_role("button").all_inner_texts() == ["Install"],
      "with no Tailscale on the tablet, Over Tailscale says Not installed and offers Install only: %r" % ts_row)
managerow("Over Tailscale").get_by_role("button", name="Install").click()
asked = page.locator("dialog[open]").inner_text()
check("the release this server pins" in asked and "No restart. reMarkable UI keeps running." in asked and ts_ran == [],
      "Install asks first, with Server packages' words, and sends nothing yet: %s" % asked)
page.locator("dialog[open]").get_by_role("button", name="Install").click()
page.get_by_text("Tailscale installed").first.wait_for(timeout=15000)
check(ts_ran == ["POST install-tailscale"], "Install runs install-tailscale once: %s" % ts_ran)
manage = folder("Manage")
managerow("Over Tailscale").get_by_role("button", name="Turn on").wait_for(timeout=15000)
check(True, "once Tailscale runs, Over Tailscale offers Turn on again")
page.unroute("**/ui/api/tablets/*/actions/install-tailscale*")
mine["system"] = had_system
mine["pieces"].pop("tailscale", None)
manage = folder("Manage")
managerow("Over Tailscale").get_by_role("button", name="Turn on").click()
confirm_text = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Turn on").click()
page.get_by_text("Reached at 100.100.1.2:2222").first.wait_for(timeout=15000)
check("port 2222" in confirm_text and "no passwords" in confirm_text and "away from home" not in manage.inner_text() and tailnet_calls[-1].endswith("/tailnet/on"), "Over Tailscale asks first, naming the port and that it takes no passwords; it works at home too")
managerow("Over Tailscale").get_by_role("button", name="Turn off").wait_for(timeout=15000)
managerow("Over Tailscale").get_by_role("button", name="Turn off").click()
page.get_by_text("Not reached over Tailscale any more").first.wait_for(timeout=15000)
check(tailnet_calls[-1].endswith("/tailnet/off"), "Turn off runs at once")
page.unroute("**/ui/api/tablets/*/tailnet/*")
# Unlink runs only on a press, with its own dialog that says what the tablet will do; Cancel sends nothing
unlinks = []
page.route("**/ui/api/tablets/*", lambda r: (unlinks.append(r.request.url), r.fulfill(status=500, body="{}")) if r.request.method == "DELETE" else r.fallback())
manage = folder("Manage")
manage.get_by_role("button", name="Remove tablet", exact=True).click()
chooser = page.locator("dialog[open]").inner_text()
check(page.locator("dialog[open]").get_by_role("button", name="Forget", exact=True).count() == 0 and "Unlink" in chooser and "Advanced" in chooser,
      "Remove tablet asks what to remove: Unlink, and Unpair under Advanced; a tablet that answers has no Forget: %r" % chooser)
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
asked = remove_pick("Unlink", manage).inner_text()
page.wait_for_function("() => document.activeElement && document.activeElement.closest('dialog[open]')", timeout=5000)
focused = page.evaluate("() => document.activeElement.innerText.trim()")
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check("Syncing goes on" in asked and "this server's key comes off the tablet" in asked and unlinks == [], "Unlink asks first, saying what the tablet will do, and Cancel unlinks nothing: %s" % asked)
check(focused == "Cancel", "Unlink is dangerous: its dialog opens with Cancel focused, so Enter runs nothing: %s" % focused)
page.unroute("**/ui/api/tablets/*")
# Manage at 375 px: nothing runs off the side
page.set_viewport_size({"width": 375, "height": 800})
manage = folder("Manage")
manage.locator("details.k-fold summary", has_text="Details").click()
wide = page.evaluate("() => document.documentElement.scrollWidth")
check(wide <= 375, "Manage fits 375 px with its Details open: %s px" % wide)
page.set_viewport_size({"width": 1280, "height": 800})
# switched on the tablet itself: its switch stops the update service at once and writes its settings later; the
# live read shows Off from the service, with no refresh
osgroup = folder("reMarkable OS")
reads.clear()
mine["system"]["engine"] = "inactive"
page.wait_for_timeout(16000)
check(len(reads) >= 1 and krow("Install updates by itself").locator(".k-status").inner_text().strip() == "Off", "updates turned off on the tablet show within one live read, without a refresh")
mine["system"]["engine"] = "active"
mine["system"].update({"pending": "1", "next": "/dev/mmcblk0p2", "autoupdate": "off", "engine": "inactive", "mods": "no", "vellumos": "3.28.0.1", "hashtabos": "3.28.0.1"})
mine["reach"] = "unreachable"
page.reload()
krow("Waiting on the tablet").get_by_text("It installs at the next restart.").wait_for(timeout=15000)
check(krow("Waiting on the tablet").locator(".k-status").inner_text().strip() == "An update" and "is away" in osgroup.inner_text(),
      "an update waiting and a tablet away are said as they are: %s" % osgroup.inner_text())
tab = folder("Tools")
check(tmarks("Mods") == ["Not running"] and tmarks("Hashtable") == ["Rebuild"] and "Built for 3.28.0.1; the tablet runs 3.29.1.0." in tab.inner_text() and tmarks("Vellum") == ["Upgrade"],
      "mods not running, an index built for other software and the mod installer set up on other software are said, in yellow and red")
check("Set up on 3.28.0.1. Upgrade Vellum from Mods." in TOOLS_ROW("Vellum").inner_text() and "vellum upgrade" not in tab.inner_text(),
      "a Vellum set up on other software says to upgrade it from Mods, with no line to run on the tablet: %s" % TOOLS_ROW("Vellum").inner_text())
check(tab.locator(".k-notice", has_text="is away").count() == 1, "a tablet that does not answer: the Tools tab says it is away")
front()
check(page.locator(".tablet-page .state-row").count() == 0 and page.locator("[data-need]").count() == 0, "a tablet that does not answer has no header card and nothing of the link to fix on its Overview")
# Forget this tablet, for one that does not answer: a dangerous press-only action whose dialog says nothing is sent,
# what stays on the tablet and what to do if it comes back; Unpair it too is its own tick, ticked each time, with what
# leaving it unticked allows next to it
forgets = []
answers = {"status": 409, "body": {"error": "the tablet answers now, so it is not forgotten: Unlink and Unpair take this server's key and its pairing off the tablet itself", "reach": "error"}}
page.route("**/ui/api/tablets/*/forget", lambda r: (forgets.append(r.request.post_data_json), r.fulfill(status=answers["status"], content_type="application/json", body=json.dumps(answers["body"]))))
manage = folder("Manage")
forgetting = remove_pick("Forget", manage)
asked = forgetting.inner_text()
page.wait_for_function("() => document.activeElement && document.activeElement.closest('dialog[open]')", timeout=5000)
focused = page.evaluate("() => document.activeElement.innerText.trim()")
check(focused == "Cancel", "Forget is dangerous: its dialog opens with Cancel focused: %s" % focused)
check("Nothing is sent to the tablet" in asked and "keeps this server's key and the cloud patches" in asked and "If it comes back" in asked and "backups and its timeline stay" in asked,
      "Forget says nothing is sent, what the tablet keeps, what stays here and what to do if it comes back: %s" % asked)
check(forgetting.locator("input[type=checkbox]").is_checked(), "Unpair it too starts ticked")
check("Without this, whoever has the tablet can still read and change your documents here." in asked, "next to the tick, the dialog says whoever has the tablet can still read and change the documents without it: %s" % asked)
forgetting.get_by_role("button", name="Cancel").click()
check(forgets == [], "Cancel forgets nothing")
remove_pick("Forget", manage)
page.locator("dialog[open]").get_by_role("button", name="Forget").click()
manage.get_by_text("Could not forget it: the tablet answers now").wait_for(timeout=15000)
check(forgets == [{"unpair": True}], "Forget sends the Unpair tick, and a tablet that answers is refused: %s" % forgets)
answers.update(status=200, body={"forgotten": True, "unpaired": False, "queuedDropped": 0})
manage.get_by_role("button", name="Try again").click()
check(page.locator("dialog[open] input[type=checkbox]").is_checked(), "Try again starts ticked again")
page.locator("dialog[open] input[type=checkbox]").uncheck()
check("whoever has the tablet can still read and change your documents here" in page.locator("dialog[open]").inner_text(), "unticked, the sentence on what that allows is still there")
page.locator("dialog[open]").get_by_role("button", name="Forget").click()
manage.get_by_text("Forgotten here").wait_for(timeout=15000)
check(forgets[-1] == {"unpair": False} and "whoever has it can still read and change your documents here" in manage.inner_text(), "forgotten without the tick: the result says it is still paired, and what that allows: %s" % forgets)
page.unroute("**/ui/api/tablets/*/forget")
front()
mine["system"].pop("hashtabos")
mine["system"]["hashtab"] = "no"
# another host key answered: the page says so and offers only the deliberate Forget its key, named apart from Manage's
# Forget this tablet
mine["reach"] = "changed"
page.reload()
need_key = page.locator("[data-need=key-changed]")
need_key.get_by_role("button", name="Forget its key").wait_for(timeout=15000)
check(need_key.get_by_role("button").all_inner_texts() == ["Forget its key"] and page.get_by_role("button", name="Link again").count() == 0 and page.locator(".tablet-head").get_by_role("button", name="Read the tablet now").count() == 0,
      "a changed host key is a Needs you item with Forget its key only: no Link again and no read")
mine["reach"] = "relink"
page.reload()
relink_need = page.locator("[data-need=relink]")
relink_need.get_by_role("button", name="Link again").wait_for(timeout=15000)
check(page.locator(".tablet-overview .k-row", has_text="Another device answers at its address").count() == 1, "a reset tablet's Link again is one Needs you item, never two")
# Link again uses the link's own key, never the password; link software too old for that gets the command once
relinks = []
page.route("**/relink", lambda r: (relinks.append(r.request.post_data), r.fulfill(status=400, content_type="application/json", body=json.dumps({"error": "the link on the tablet is older than this server: link it again", "reach": "relink"}))))
relink_need.get_by_role("button", name="Link again").click()
again = page.locator("dialog[open]")
again.locator(".link-ways").wait_for(timeout=10000)
check(len(relinks) == 1 and not relinks[0] and "command" not in again.inner_text().lower(),
      "Link again sends no password and, for link software too old, opens the link's three ways, with no command: %s" % relinks)
again.get_by_role("button", name="Cancel").click()
page.unroute("**/relink")
page.route("**/relink", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps(dict(mine, reach="ok"))))
relink_need.get_by_role("button", name="Link again").click()
page.get_by_text("Linked, reMarkable OS 3.29.1.0").wait_for(timeout=10000)
check(page.locator("dialog[open]").count() == 0, "Link again over the key needs no dialog at all")
# Link again also stays in Manage
manage = folder("Manage")
check(managerow("Link again").get_by_role("button", name="Link again").count() == 1, "Manage keeps Link again beside Unlink")
page.unroute("**/relink")
folder("Tools")
check(tmarks("Hashtable") == ["Missing"] and TOOLS_ROW("Hashtable").locator(".k-dot.bad").count() == 1, "no index for the mods is Missing, in red")
mine["reach"] = "ok"
del mine["system"]
osgroup = folder("reMarkable OS")
slot("Running partition").wait_for(timeout=15000)
check(osgroup.locator(".sw-slot").count() == 1 and osgroup.locator(".k-row").count() == 0 and osgroup.get_by_role("button").count() == 0, "with nothing read yet, Software shows the software only")
tab = folder("Tools")
TOOLS_ROW("Reconnect").get_by_role("button", name="Reconnect").click()
page.locator("dialog[open]").get_by_role("button", name="Reconnect").click()
# a folder's head only opens and closes it, so it is not one of the buttons that wait; This tablet's rows are Manage's,
# which stay pressable and say why they cannot run now
link_buttons = "() => [...document.querySelectorAll('.tablet-section button:not(.k-foldg-head)')].filter((b) => !b.closest('#tools-manage'))"
page.wait_for_function("() => (%s)().length > 0 && [...(%s)()].every((b) => b.disabled)" % (link_buttons, link_buttons), timeout=10000)
check(len(held_action) == 1, "while an action runs on the tablet, every button of the link waits")
held_action[0].fulfill(status=200, content_type="application/json", body='{}')
page.wait_for_function("() => [...(%s)()].every((b) => !b.disabled)" % link_buttons, timeout=10000)
check(True, "the buttons come back once the action ends")
page.unroute("**/actions/reapply")
# the software changed since the patches and proxy went on: the Reconnect row says why and is the main button, run
# on the owner's press only: asked first, then the patches, then the proxy, whose installer restarts the app
redone = []
page.route(re.compile(r".*/actions/(install-patches|reapply|restart|vellum-reenable)(\?.*)?$"), lambda r: (redone.append(r.request.url.split("/actions/")[1]) if r.request.method == "POST" else None, r.fulfill(status=200, content_type="application/json", body="{}")))
mine["softwareChanged"] = {"from": "3.22.0.64", "to": "3.29.1.0", "left": ["patches", "proxy"]}
tab = folder("Tools")
changed_row = TOOLS_ROW("Reconnect")
changed_row.get_by_text("Its update to 3.29.1.0 removed the link to this server.").wait_for(timeout=15000)
check(tmarks("Reconnect") == ["Needed"] and changed_row.locator("button.primary", has_text="Reconnect").count() == 1, "a changed software makes Reconnect the main button, with why in one line: %s" % changed_row.inner_text())
page.wait_for_timeout(500)
check(redone == [], "nothing is set up again by itself: %s" % redone)
changed_row.get_by_role("button", name="Reconnect").click()
asked = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
check("Reconnect after the update to 3.29.1.0?" in asked and "reMarkable UI restarts once" in asked and redone == [], "Reconnect asks first, says the tablet restarts its app, and runs nothing when declined: %s" % asked)
changed_row.get_by_role("button", name="Reconnect").click()
page.locator("dialog[open]").get_by_role("button", name="Reconnect").click()
page.locator(".k-result", has_text="Reconnected").wait_for(timeout=10000)
# with Vellum on the tablet the mods' system files are set up again between the two
vellum = ["vellum-reenable"] if mine.get("system", {}).get("vellum") == "yes" else []
check(redone == ["install-patches?replace=true"] + vellum + ["reapply?replace=true"], "the patches first, then the proxy: %s" % redone)
# only the patches left: they are written, and the app restarts to load them
redone.clear()
mine["softwareChanged"] = {"from": "3.22.0.64", "to": "3.29.1.0", "left": ["patches"]}
tab = folder("Tools")
TOOLS_ROW("Reconnect").get_by_text("Its update to 3.29.1.0").wait_for(timeout=15000)
TOOLS_ROW("Reconnect").get_by_role("button", name="Reconnect").click()
page.locator("dialog[open]").get_by_role("button", name="Reconnect").click()
page.locator(".k-result", has_text="Reconnected").wait_for(timeout=10000)
check(redone == ["install-patches?replace=true"] + vellum + ["restart"], "without the proxy, the app restarts on its own step: %s" % redone)
# a start from its way back on the same software: Reconnect, which says why Restart is not enough
redone.clear()
mine["softwareChanged"] = {"from": "3.29.1.0", "to": "3.29.1.0", "left": ["patches", "proxy"], "slot": 2, "slotFrom": 3}
tab = folder("Tools")
slot_row = TOOLS_ROW("Reconnect")
slot_row.get_by_text("It started from the standby partition").wait_for(timeout=15000)
check(tmarks("Reconnect") == ["Needed"] and "slot" not in slot_row.inner_text().lower(), "a start from the standby partition is said without the word slot: %s" % slot_row.inner_text())
slot_row.get_by_role("button", name="Reconnect").click()
asked = page.locator("dialog[open]").inner_text()
page.locator("dialog[open]").get_by_role("button", name="Reconnect").click()
page.locator(".k-result", has_text="Reconnected").wait_for(timeout=10000)
check("standby partition" in asked and redone == ["install-patches?replace=true"] + vellum + ["reapply?replace=true"], "Reconnect asks first, then the patches and the proxy: %s %s" % (asked, redone))
del mine["softwareChanged"]
folder("Tools")
page.wait_for_timeout(300)
check(TOOLS_ROW("Reconnect").locator(".k-status").count() == 0 and TOOLS_ROW("Reconnect").locator("button.primary").count() == 0, "once nothing waits, Reconnect is a plain row again")
page.unroute(re.compile(r".*/actions/(install-patches|reapply|restart|vellum-reenable)(\?.*)?$"))
# leave the tablet's page before its stubs go: its page reads the tablet every 15 seconds
page.goto(base + "/settings/devices")
page.locator(".device-row").first.wait_for(timeout=15000)
page.unroute("**/ui/api/tablets/*/check*")
page.unroute("**/ui/api/tablets")
# Add a tablet: a page of three steps. Nothing is made on the server until Add, which asks once and says what the
# tablet will do, links with the key that answered, sets it up and waits for the one step left on the tablet
added = []
note_add = lambda r: added.append(r.url) if r.method == "POST" and r.url.endswith("/ui/api/tablets") else None
page.on("request", note_add)
check(page.locator(".devices-page .k-pagehead").get_by_role("button", name="Add a tablet").count() == 1, "Add a tablet is the page's own button, in its head")
page.get_by_role("button", name="Add a tablet").click()
page.wait_for_url("**/settings/devices/add", timeout=15000)
addp = page.locator(".add-tablet")
addp.locator(".add-steps").wait_for(timeout=15000)
check(addp.locator(".add-steps > li h2").all_text_contents() == ["How does this server reach it?", "Where is it?", "Add it"] and "command" not in addp.inner_text().lower(),
      "Add a tablet is a page of three steps, with no command: %s" % addp.locator(".add-steps > li h2").all_text_contents())
check(addp.locator(".k-chip").all_text_contents() == ["Local", "Tailscale", "USB"], "three ways this server reaches it: %s" % addp.locator(".k-chip").all_text_contents())
radius = addp.locator(".k-chip").first.evaluate("(e) => parseFloat(getComputedStyle(e).borderTopLeftRadius)")
check(radius <= 8, "the ways have square corners, not a pill: %spx" % radius)
check(addp.locator(".add-steps > li").first.locator("p").count() == 0, "the ways stand by their names, with no sentence under them")
addp.get_by_role("button", name="USB", exact=True).click()
check(addp.get_by_label("Its address").input_value() == "10.11.99.1", "USB fills in the tablet's address over the cable")
addp.get_by_role("button", name="Tailscale").click()
check(addp.locator("input[type=password]").count() == 0 and addp.get_by_label("Its Tailscale name").count() == 1, "over Tailscale: its name, and no password")
addp.get_by_role("button", name="Local", exact=True).click()
check(addp.get_by_role("button", name="Add the tablet").is_disabled(), "Add waits for the address and the password")
page.wait_for_timeout(500)
page.remove_listener("request", note_add)
check(added == [], "opening the page makes nothing on the server: %s" % added)
calls = []
listed_add = [{"device": "new-add", "linked": True, "unpaired": True, "current": True, "version": "3.29.1.0", "product": "reMarkable Paper Pro Move", "pairing": {"left": 250, "token": True, "code": ""}, "pairExpired": False}]
page.route("**/ui/api/tablets", lambda r: (calls.append("add"), r.fulfill(status=200, content_type="application/json", body='{"device": "new-add"}')) if r.request.method == "POST"
           else r.fulfill(status=200, content_type="application/json", body=json.dumps({"links": listed_add})))
page.route("**/tablets/new-add/probe", lambda r: (calls.append("probe"), r.fulfill(status=200, content_type="application/json", body=json.dumps({"device": "new-add", "address": "192.0.2.10", "password": True, "fingerprint": "SHA256:CHANGE_ME"}))))
page.route("**/tablets/new-add/link", lambda r: (calls.append(r.request.post_data_json), r.fulfill(status=200, content_type="application/json", body=json.dumps({"linked": True, "version": "3.29.1.0", "product": "reMarkable Paper Pro Move", "fingerprint": "SHA256:CHANGE_ME", "tested": True}))))
page.route("**/tablets/new-add/actions/pair", lambda r: (calls.append("pair"), r.fulfill(status=200, content_type="application/json", body='{"token": true, "code": "", "typed": false}')))
addp.get_by_label("Its address").fill("192.0.2.10")
addp.locator("input[type=password]").fill("CHANGE_ME")
# a key to check that is not the one that answers: nothing is sent to that tablet
addp.get_by_text("Check its key").click()
addp.get_by_label("Tablet's key").fill("SHA256:SOMETHING_ELSE")
addp.get_by_role("button", name="Add the tablet").click()
asked = page.locator("dialog[open]").inner_text()
check("Add the tablet?" in asked and "reMarkable UI restarts once. Nothing on it is deleted." in asked and "192.0.2.10" in asked and "minutes" not in asked, "Add asks once and says what the tablet will do: %s" % asked)
check("minutes" not in addp.inner_text(), "Add a tablet says no time it takes")
page.locator("dialog[open]").get_by_role("button", name="Add the tablet").click()
page.locator(".add-tablet .k-result.failed").wait_for(timeout=10000)
step3 = addp.locator(".add-steps > li").nth(2).locator(".k-group").bounding_box()["width"]
check(addp.locator(".k-result.failed").bounding_box()["width"] >= 0.9 * step3, "a failure in Add takes the row's whole width, so its words wrap inside the box")
check("Another key answered at 192.0.2.10" in addp.locator(".k-result.failed").inner_text() and calls == ["add", "probe"], "another key at the address stops it before the password is sent: %s" % calls)
addp.get_by_label("Tablet's key").fill("")
addp.locator(".k-result.failed").get_by_role("button", name="Try again").click()
page.locator("dialog[open]").get_by_role("button", name="Add the tablet").click()
wait = addp.locator(".add-wait")
wait.wait_for(timeout=10000)
check(calls[:2] == ["add", "probe"] and calls.count("add") == 1 and calls[3] == {"password": "CHANGE_ME", "confirmed": "SHA256:CHANGE_ME"} and calls[-1] == "pair",
      "a second try uses the same new tablet, sends the password once with the key that answered, then sets it up: %s" % calls)
check("disconnect, then pair" in wait.inner_text() and addp.locator("input[type=password]").input_value() == "", "then it waits for the one step left on the tablet, and the password is gone from the form")
listed_add.clear()
addp.locator(".k-result", has_text="is paired").wait_for(timeout=10000)
check(addp.locator(".k-result", has_text="is paired").get_by_role("link", name="Open its page").get_attribute("href") == "/tablet/new-add", "once it pairs, the page says so and opens the tablet's page")
check(addp.locator(".pinned-key").inner_text().strip() == "Tablet key SHA256:CHANGE_ME, pinned", "the result keeps the tablet's pinned key to compare afterwards")
shot("add-tablet")
page.set_viewport_size({"width": 375, "height": 812})
page.reload()
addp.locator(".add-steps").wait_for(timeout=15000)
wide = page.evaluate("() => [document.documentElement.scrollWidth, ...[...document.querySelectorAll('.add-tablet .k-row, .add-tablet .field')].map((r) => Math.ceil(r.getBoundingClientRect().right))].filter((w) => w > 375)")
check(wide == [], "at 375 px Add a tablet fits the screen: %s" % wide)
page.set_viewport_size({"width": 1280, "height": 800})
# over Tailscale, an approval its rules ask for is a step of Add: a calm box under its name with the link and Copy,
# the progress across the row says it waits for it, and Add goes on by itself once approved
ts_add = {"body": {"waiting": True, "approve": "https://login.tailscale.com/a/CHANGE_ME"}}
page.route("**/tablets/new-add/tailscale", lambda r: r.fulfill(status=202 if r.request.method == "POST" else 200, content_type="application/json", body=json.dumps(ts_add["body"])))
addp.get_by_role("button", name="Tailscale").click()
addp.get_by_label("Its Tailscale name").fill("paper-pro-move")
addp.get_by_role("button", name="Add the tablet").click()
page.locator("dialog[open]").get_by_role("button", name="Add the tablet").click()
box = addp.locator(".add-steps > li").nth(1).locator(".tailscale-approve")
box.wait_for(timeout=10000)
check(box.locator("a").get_attribute("href") == "https://login.tailscale.com/a/CHANGE_ME" and box.locator("a").get_attribute("target") == "_blank" and box.get_by_role("button", name="Copy").count() == 1
      and addp.locator(".k-result.failed").count() == 0, "Add over Tailscale shows the approval under the name, with its link and Copy, and no error")
addp.get_by_text("Waiting for your approval in Tailscale").first.wait_for(timeout=5000)
step3 = addp.locator(".add-steps > li").nth(2).locator(".k-group").bounding_box()["width"]
check(addp.locator(".k-progress").bounding_box()["width"] >= 0.9 * step3, "Add's progress takes the row's whole width")
ts_add["body"] = {"linked": True, "version": "3.29.1.0", "product": "reMarkable Paper Pro Move", "fingerprint": "", "tested": True}
addp.locator(".k-result", has_text="is paired").wait_for(timeout=15000)
check(box.count() == 0, "once approved, Add goes on by itself and the box goes")
page.unroute("**/tablets/new-add/tailscale")
for r in ["**/ui/api/tablets", "**/tablets/new-add/probe", "**/tablets/new-add/link", "**/tablets/new-add/actions/pair"]:
    page.unroute(r)
page.goto(base + "/settings/devices")
other = page.evaluate("async (d) => (await fetch('/ui/api/tablets/' + d + '/actions/anything')).status", device)
check(other == 404, "only the link's named actions exist: %s" % other)
# a tablet Pair waits for: its page shows the step left on the tablet and no Pair to press, after a reload too
waiting = {"device": "new-0123456789ab", "linked": True, "unpaired": True, "current": True, "version": "3.29.1.0", "product": "reMarkable Paper Pro Move", "pairing": {"left": 250, "token": True, "code": ""}, "pairExpired": False, "fingerprint": "SHA256:CHANGE_ME"}
listed = [waiting]
page.route("**/ui/api/tablets", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"links": listed})))
page.goto(base + "/devices/new-0123456789ab")
held = page.locator(".ob-row:has-text('Waiting for the tablet')")
held.wait_for(timeout=15000)
step = held.inner_text()
check(held.get_by_role("button", name="Pair").count() == 0 and "disconnect, then pair" in step, "while Pair waits for the tablet, its page says the one step left and Pair waits: %s" % step)
kept = page.locator(".ob-row", has_text="Tablet's key").inner_text()
check("SHA256:CHANGE_ME" in kept and "pinned" in kept, "the tablet's key stays to read on its page after the link: %s" % kept)
# its steps: linked and paired, now on the tablet
held.get_by_role("button", name="Steps").click()
sheet = page.locator("dialog[open]")
sheet.locator(".stepper li.now").wait_for(timeout=5000)
now = sheet.locator(".stepper li.now").inner_text()
done = sheet.locator(".stepper li.done svg").count()
bodies = sheet.locator(".step-body").evaluate_all("(b) => b.filter((e) => e.offsetParent !== null).map((e) => e.dataset.step)")
pinned = sheet.locator(".pinned-key").inner_text()
check(pinned == "Tablet key SHA256:CHANGE_ME, pinned", "Pair's steps keep the tablet's key in one line: %s" % pinned)
check(now.endswith("On the tablet") and done == 2 and "disconnect, then pair" in sheet.inner_text(), "Pair's steps wait on the tablet's step, the two before it ticked: %s, %s done" % (now, done))
check(bodies == ["tablet"] and sheet.locator(".step-body .spinner").count() == 1 and sheet.locator("button.primary").count() == 0, "while it waits, the dialog shows only the tablet's step: a spinner and one line: %s" % bodies)
# the tablet pairs: its link becomes the device's, and the dialog says so with all three steps ticked
listed.clear()
sheet.get_by_text("The tablet is paired").wait_for(timeout=10000)
ticked = sheet.locator(".stepper li.done svg").count()
buttons = [b.strip() for b in sheet.get_by_role("button").all_inner_texts()]
check(ticked == 3 and sheet.locator(".spinner").count() == 0 and buttons == ["Done"], "once the tablet pairs, all three steps are ticked and Done is the one button: %s ticked, %s" % (ticked, buttons))
sheet.get_by_role("button", name="Done").click()
page.unroute("**/ui/api/tablets")
page.goto(base + "/devices/" + device + "/manage")
page.get_by_role("button", name="Rename", exact=True).wait_for(timeout=15000)
page.get_by_role("button", name="Rename", exact=True).click()
page.locator("dialog input[type=text]").fill("Work laptop")
page.locator("dialog[open]").get_by_role("button", name="Save").click()
page.wait_for_selector(".tablet-head .tablet-name:has-text('Work laptop')", timeout=15000)
check(True, "a device is renamed")
page.goto(base + "/settings/devices")
page.wait_for_selector(".device-row:has-text('Work laptop')", timeout=15000)
check(True, "the list shows the new name")
page.get_by_role("link", name="Pair with a code").click()
page.get_by_role("button", name="Pair with a code").click()
page.wait_for_function("() => /^[a-z]{8}$/.test(document.querySelector('output')?.innerText || '')", timeout=15000)
first = page.inner_text("output")
page.get_by_role("button", name="New code").click()
page.wait_for_function("(old) => { const t = document.querySelector('output').innerText; return t && t !== old; }", arg=first, timeout=15000)
check(True, "New code replaces the pairing code")
page.goto(base + "/connect")
page.wait_for_url("**/devices", timeout=15000)
check(True, "the old /connect address still works")

# The tablet's Mods tab: Vellum's mods for it in one list (box and star on the left, a click opens the preview), one
# select for the order, the views as chips; every change asks with the plan read from the tablet and says what the
# tablet will do; what the tablet holds back can run later, and the waiting action shows at the top with Cancel.
mods_over = {"added": True, "autoCheck": True, "checkedAt": "2026-12-17T00:00:00Z", "checkError": "", "packages": 704,
             "tablets": [{"device": device, "name": "Move", "model": "Chiappa", "readAt": "", "vellum": True, "upgrades": 1}]}
def mods_row(name, state, installed=""):
    return {"name": name, "description": name + " for the tablet", "version": "2.0-r0", "installed": installed, "state": state, "license": "MIT",
            "url": "", "size": 1, "needs": ["xovi"] if name == "appload" else [], "notWith": [], "fits": True, "why": "", "chosen": True, "kept": False,
            "categories": ["launchers"] if name == "appload" else ["utilities"], "downloads": {"appload": 90, "tailscale": 50}.get(name, 10), "added": 1765000000, "framework": name == "xovi",
            "author": "dev-b" if name in ("xovi", "tripletap") else "dev-a", "status": "maintained", "released": "2026-11-17T22:59:31Z", "firstReleased": "2026-01-27T18:18:23Z", "downloadsAll": 900}
mods_tab = {"device": device, "model": "Paper Pro Move", "os": "3.29.1.0", "osver": "3.29.1.0", "vellum": True, "reenable": "unneeded", "readAt": "", "error": "", "busy": False,
            "rows": [mods_row("appload", "none"), mods_row("xovi", "installed", "2.0-r0"), mods_row("tailscale", "update", "1.0-r0"), mods_row("tripletap", "changed", "2.0-r0"),
                     {**mods_row("homecloud-converter", "none"), "source": "homecloud", "title": "Convert"},
                     {**mods_row("homecloud-tripletap", "installed", "1.0.0"), "source": "homecloud", "title": "Triple-tap", "repair": True},
                     {**mods_row("old-mod", "none"), "fits": False, "why": "needs software before 3.29", "status": "unmaintained"}], "starred": []}
mods_plan = {"steps": [{"verb": "add", "name": "xovi-extensions", "to": "19.0.1-r1", "why": "appload needs it"}, {"verb": "add", "name": "appload", "to": "2.0-r0"}], "problems": [], "notes": [], "restart": True}
mods_ran, mods_offers, link_ran, mods_stars, mods_queued, mods_previews = [], [], [], [], [], []
mods_held = {"ok": False, "changed": [], "lines": [], "ui": "running",
             "error": "Removed xovi. The tablet's app was started 2 times in the last 10 minutes, so the tablet holds the rest back: try again in 7 minutes.",
             "held": {"verb": "remove", "names": ["tripletap"], "seconds": 401, "exact": True, "queueable": True}}
mods_away = {"on": False}


def answer_mods(r):
    u = r.request.url.split("/ui/api/mods")[1]
    # an away tablet: what reads the tablet now gets no answer, the server's last read stays
    if mods_away["on"] and r.request.method == "GET" and ("/upgrade/" in u or "/remove/" in u) or mods_away["on"] and u.endswith("/selection"):
        return r.abort("timedout")
    if u.startswith("/stars/"):
        mods_stars.append((u, json.loads(r.request.post_data)["starred"]))
        body = {"starred": ["appload"] if json.loads(r.request.post_data)["starred"] else []}
    elif u.endswith("/selection"):
        body = {**mods_plan, "vellum": ["appload"], "offerTripletap": True, "tripletapTicked": True, "items": []}
    elif u.endswith("/offer"):
        mods_offers.append(json.loads(r.request.post_data)["tripletap"])
        body = {"answered": True}
    elif "/queue" in u:
        mods_queued.append((r.request.method, u.split("/tablets/")[1].split("/", 1)[1], json.loads(r.request.post_data) if r.request.post_data else None))
        mods_tab["queued"] = {"verb": "remove", "names": ["tripletap"], "at": "2026-12-18T14:32:00Z"} if r.request.method == "PUT" else None
        body = mods_tab["queued"] or {"cancelled": True}
    elif r.request.method == "POST" and "/remove/" in u:
        mods_ran.append(u.split("/", 3)[3])
        body = mods_held
    elif r.request.method == "POST" and u.startswith("/tablets/"):
        mods_ran.append(u.split("/", 3)[3])
        body = {"ok": True, "changed": [], "restart": False, "lines": [], "ui": ""}
    elif u.endswith("/upgrade/all"):
        body = {"steps": [{"verb": "upgrade", "name": "tailscale", "from": "1.0-r0", "to": "2.0-r0"}], "problems": [], "notes": [], "restart": False}
    elif "/remove/" in u:
        body = {"steps": [{"verb": "remove", "name": "xovi", "from": "2.0-r0"}, {"verb": "remove", "name": "tripletap", "from": "2.0-r0"}], "problems": [], "notes": [], "restart": True}
    elif u.endswith("/packages/appload/readme"):
        mods_previews.append("readme")
        body = {"html": '<h3>appload</h3><p>Opens apps.</p><p><img src="/ui/api/mods/tablets/%s/packages/appload/readme/pictures/0" alt=""></p>' % device,
                "link": "https://raw.githubusercontent.com/example/appload/0123abcd/README.md"}
    elif "/pictures/" in u:
        mods_previews.append("picture")
        r.fulfill(status=200, content_type="image/png", body=base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII="))
        return
    elif "/packages/" in u:
        mods_previews.append(u.rsplit("/", 1)[1])
        body = {"name": "appload", "maintainer": "Example Keeper", "donate": "https://example.com/give",
                "readme": {"shown": True, "link": "https://raw.githubusercontent.com/example/appload/0123abcd/README.md"}, "changelog": {"shown": False, "link": "https://example.com/CHANGES"},
                "versions": [{"version": "2.0-r0", "os": "3.28 or later", "models": [], "notModels": [], "size": 1, "built": 1, "fits": True, "why": ""},
                             {"version": "1.0-r0", "os": "before 3.20", "models": ["reMarkable 2"], "notModels": [], "size": 1, "built": 1, "fits": False, "why": "needs software before 3.20"}]}
    elif u.startswith("/tablets/"):
        body = mods_tab
    else:
        body = mods_over
    r.fulfill(status=200, content_type="application/json", body=json.dumps(body))
page.route("**/ui/api/mods**", answer_mods)
# a good time for changes unless a step says otherwise, so a press runs now and is not queued
mods_ready = {"body": json.dumps(ready_base)}
page.route("**/ui/api/tablets/*/readiness", lambda r: r.fulfill(status=200, content_type="application/json", body=mods_ready["body"]))
page.route("**/actions/install-*", lambda r: (link_ran.append(r.request.url.rsplit("/", 1)[1]), r.fulfill(status=200, content_type="application/json", body="{}")))
page.set_viewport_size({"width": 1280, "height": 800})
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
mod_names = lambda: page.locator(".mods-row .mods-name").all_inner_texts()
# a plan's lines as the kit's Plan shows them: the word, then the text
plan_text = lambda: " | ".join(page.locator("dialog .k-plan li").evaluate_all("ls => ls.map(l => [...l.children].map(c => c.textContent).join(' '))"))
# the list: Vellum's mods only, what does not fit hidden until asked for, the most used first
check(mod_names() == ["AppLoad", "tailscale", "tripletap", "xovi"], "the list holds Vellum's mods that fit, the most used first, and no piece of this server: %s" % mod_names())
check("Everything is up to date" in page.locator(".update-everything").inner_text(), "the Mods tab has Update everything, the Overview's plan for this tablet")
appload_row = page.locator(".mods-row", has_text="The launcher for mod apps")
check("The launcher for mod apps" in appload_row.inner_text() and "appload for the tablet" not in appload_row.inner_text(),
      "a part mods stand on is named as the community names it, with one plain line: %s" % appload_row.inner_text())
check(appload_row.evaluate("e => !!e.firstElementChild.querySelector('.k-check') && !!e.firstElementChild.querySelector('.k-star')"), "the box and the star sit to the left of the name")
check(page.locator(".mods-row", has_text="tailscale").locator(".k-tag").inner_text() == "Upgrade" and page.locator(".mods-row", has_text="The mod loader").locator(".k-tag").inner_text() == "Installed",
      "a row says in one tag whether it is installed or has an upgrade")
page.get_by_label("Compatible only").uncheck()
page.wait_for_timeout(300)
check(page.locator(".mods-row:has-text('old-mod')").count() == 0, "what is not kept up stays hidden on its own switch")
page.get_by_label("Hide unmaintained").uncheck()
page.wait_for_selector(".mods-row:has-text('old-mod')", timeout=15000)
check("Not compatible" in page.locator(".mods-row", has_text="old-mod").inner_text() and "Unmaintained" in page.locator(".mods-row", has_text="old-mod").inner_text(),
      "switched off, what is not compatible or unmaintained shows, marked")
page.get_by_label("Compatible only").check()
page.get_by_label("Hide unmaintained").check()
# reManager's manner: the views are underlined tabs, Installed with its count; under them the categories, each a
# button with its count: All, Starred, Server packages, then Vellum's
# a strip of tabs is one line with no scrollbar of its own: nothing in it reaches past its height
strips = page.evaluate("() => [...document.querySelectorAll('[role=tablist], .tablet-tabs')].map((e) => [e.className, e.scrollHeight, e.clientHeight, getComputedStyle(e).overflowY])")
check(len(strips) >= 2 and all(st[1] == st[2] and st[3] == "hidden" for st in strips), "every tab strip is as high as its tabs and scrolls sideways only: %s" % strips)
views = page.locator(".mods-views").get_by_role("tab").all_inner_texts()
check([" ".join(v.split()) for v in views] == ["Discover", "Installed 3", "Upgrades"] and page.locator(".mods-views [aria-selected=true]").inner_text() == "Discover",
      "the views are Discover, Installed with its count and Upgrades: %s" % views)
cats = [" ".join(c.split()) for c in page.get_by_role("group", name="Category").get_by_role("button").all_inner_texts()]
check(cats == ["All 4", "Starred 0", "Server packages 2", "Utilities 3", "Launchers 1"], "the categories each say how many: %s" % cats)
page.get_by_role("button", name=re.compile("^Launchers")).click()
check(mod_names() == ["AppLoad"], "a category narrows the list to one of Vellum's categories: %s" % mod_names())
page.get_by_role("button", name=re.compile("^All")).click()
# the developer, with how many
page.get_by_role("button", name="Developer").click()
page.get_by_role("option", name="dev-b (2)").click()
check(mod_names() == ["tripletap", "xovi"], "Developer narrows the list to one developer's mods: %s" % mod_names())
page.get_by_role("button", name="Developer").click()
page.get_by_role("option", name="Any developer").click()
# this server's packages are a category of their own, the same rows as on Tools: with the Mods tab, their buttons are
# here and Tools shows their states only
had_pieces = dict(mine.get("pieces") or {})
mine["pieces"] = dict(had_pieces)
page.route("**/ui/api/tablets", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"links": [mine]})))
mine["pieces"].update({"tripletap": {"state": "current", "installed": "1.1.1", "pinned": "1.1.1"}, "converter": {"state": "none", "installed": "", "pinned": "1.0"},
                       "tailscale": {"state": "changed", "installed": "Vellum's", "pinned": "1.104.5"},
                       "keepawake": {"state": "current", "installed": "0.1.0", "pinned": "0.1.0", "repair": True}})
page.reload()
page.wait_for_selector(".mods-row", timeout=15000)
page.get_by_role("button", name=re.compile("^Server packages")).click()
srv = lambda t: page.locator(".mods-list .k-row", has=page.locator(".t").filter(has_text=re.compile("^%s$" % re.escape(t))))
srv("rmConverter").wait_for(timeout=15000)
sbuttons = lambda t: [b.strip() for b in srv(t).get_by_role("button").all_inner_texts()]
check(sbuttons("rmConverter") == ["Install"] and sbuttons("rmTripletap") == [] and sbuttons("Tailscale") == ["Install"] and page.locator(".mods-row").count() == 0,
      "Server packages in Mods are the Tools rows, with their buttons: %s %s %s" % (sbuttons("rmConverter"), sbuttons("rmTripletap"), sbuttons("Tailscale")))
check(sbuttons("rmKeepAwake") == ["Remove", "Repair"], "rmKeepAwake is a Server package too, with its Remove and its Repair: %s" % sbuttons("rmKeepAwake"))
srv("rmConverter").get_by_role("button", name="Install").click()
page.locator("dialog[open]").get_by_role("button", name="Install").click()
page.locator(".k-result", has_text="rmConverter installed").wait_for(timeout=10000)
check(link_ran[-1:] and link_ran[-1].startswith("install-converter"), "Install in Mods runs the package's own action once: %s" % link_ran)
link_ran.clear()
# a press's result sits under the name on its own line, so the name keeps its width at every width
narrow = {}
for w in (375, 790, 1280):
    page.set_viewport_size({"width": w, "height": 800})
    narrow[w] = srv("rmConverter").locator(":scope > .main").evaluate("e => e.getBoundingClientRect().width")
check(all(v > 80 for v in narrow.values()), "a Server package's name keeps its width beside a press's result: %s" % narrow)
page.set_viewport_size({"width": 1280, "height": 800})
# an action of a package that runs, read from the server: its row says so, from any page, and its buttons are off
mods_ready["body"] = json.dumps({**ready_base, "goodTime": False, "reason": "Another action runs.",
                                 "busy": {"what": "another action (installing Tailscale)", "action": "install-tailscale", "since": "2026-01-01T00:00:00Z",
                                          "sent": 12000000, "total": 30000000}})
page.reload()
page.wait_for_selector(".mods-row", timeout=15000)
page.get_by_role("button", name=re.compile("^Server packages")).click()
srv("Tailscale").locator(":scope > .m", has_text="Installing").wait_for(timeout=15000)
offs = srv("Tailscale").get_by_role("button").evaluate_all("bs => bs.map(b => b.disabled)")
check(offs and all(offs), "while its install runs, Tailscale's row says Installing and its buttons are off: %s" % offs)
check("12.0 of 30.0 MB sent" in srv("Tailscale").locator(":scope > .m").inner_text(), "the row says the bytes sent: %s" % srv("Tailscale").locator(":scope > .m").inner_text())
check(srv("rmConverter").locator(":scope > .m", has_text="Installing").count() == 0, "another package's row does not say Installing")
mods_ready["body"] = json.dumps(ready_base)
page.unroute("**/ui/api/tablets")
mine["pieces"] = had_pieces
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
page.get_by_role("button", name=re.compile("^All")).click()
# the settings are not under the list: Settings, at its top, opens them as a page of their own
check(page.get_by_text("Look for upgrades every day").count() == 0, "nothing of the settings is under the list")
page.locator(".mods-tools").get_by_role("link", name="Settings").click()
page.wait_for_url("**/mods/settings", timeout=15000)
page.get_by_text("Look for upgrades every day").wait_for(timeout=15000)
check(page.get_by_role("button", name="Read again").count() == 1 and page.get_by_role("button", name="Remove", exact=True).count() == 1 and page.locator(".mods-row").count() == 0,
      "Settings for mods is its own page: the daily check, the mod list, Remove, and no list")
# removing the Mods connection asks what stays on the tablet: Vellum and the mods by default, or Vellum alone goes,
# or Vellum and its mods; each choice says what it does, and nothing runs before the press
ran_before = (len(link_ran), len(mods_ran))
page.get_by_role("button", name="Remove", exact=True).click()
leave = page.locator("dialog[open]")
check([l.inner_text().strip() for l in leave.locator(".mods-leave label").all()] == ["Keep Vellum and the mods on the tablet", "Remove Vellum, keep the mods", "Remove Vellum and its mods"]
      and leave.get_by_label("Keep Vellum and the mods on the tablet").is_checked() and "Nothing changes on the tablet" in leave.inner_text(),
      "removing the Mods connection offers three choices, keeping Vellum and the mods by default")
leave.get_by_label("Remove Vellum and its mods").check()
check("with their settings and data" in leave.inner_text() and "restarts once" in leave.inner_text() and leave.get_by_role("button", name="Remove Vellum and the connection").count() == 1,
      "removing Vellum and its mods says what goes with them and that the app restarts: %s" % leave.inner_text())
leave.get_by_role("button", name="Cancel").click()
check((len(link_ran), len(mods_ran)) == ran_before, "cancelled, nothing ran")
page.get_by_role("link", name="Mods").first.click()
page.wait_for_selector(".mods-row", timeout=15000)
page.get_by_role("button", name="Order").click()
page.get_by_role("option", name="Name").click()
check(mod_names() == sorted(mod_names(), key=str.lower), "the one select orders the list: %s" % mod_names())
page.get_by_role("tab", name="Upgrades").click()
check(mod_names() == ["tailscale"], "Upgrades lists what has an upgrade")
page.get_by_role("tab", name=re.compile("^Installed")).click()
check(sorted(mod_names()) == ["tailscale", "tripletap", "xovi"], "Installed lists what the tablet has")
page.get_by_role("tab", name="Discover").click()
page.get_by_label("Search mods").fill("launchers")
check(mod_names() == ["AppLoad"], "the search finds a mod by its category too")
page.get_by_label("Search mods").fill("")
# a star is kept on the server, and Starred lists it
appload_row.get_by_role("button", name="Star AppLoad").click()
page.wait_for_selector(".mods-row .k-star.on", timeout=15000)
page.get_by_role("button", name=re.compile("^Starred")).click()
check(mods_stars == [("/stars/appload", True)] and mod_names() == ["AppLoad"], "a star is kept on the server and Starred lists it: %s" % mods_stars)
page.get_by_role("button", name=re.compile("^All")).click()
# a click opens the preview beside the list: what it does, whether it works on this tablet, its README read by the server
elsewhere = []
def note_elsewhere(q):
    if not q.url.startswith(base):
        elsewhere.append(q.url)
page.on("request", note_elsewhere)
appload_row.get_by_role("button", name="Preview AppLoad").click()
pane = page.locator(".k-pane")
pane.get_by_text("Kept in Vellum by").wait_for(timeout=15000)
about = pane.inner_text()
check("Works on 3.29.1.0" in about and "Example Keeper" in about and "xovi, installed with it" in about and pane.get_by_role("button", name="Install").count() == 1,
      "the preview says it works on this tablet, who keeps it, what it needs, and offers Install: %s" % about)
check("Every model" in about and "3.28 or later" in about and "MIT" in about and "Launchers" in about,
      "a mod's page says the models and software it is for, its licence and its kind, as reManager does: %s" % about)
pane.locator(".mods-pics img").first.wait_for(timeout=15000)
page.wait_for_function("() => document.querySelector('.mods-pics img')?.naturalWidth > 0", timeout=15000)
check(pane.locator(".mods-pics img").count() == 1 and "picture" in mods_previews, "the README's pictures show at the top of its page, through this server: %s" % mods_previews)
pane.get_by_role("tab", name="Versions").click()
versions = pane.locator(".mods-versions").inner_text()
check("2.0-r0" in versions and "1.0-r0" in versions and "reMarkable 2" in versions and "needs software before 3.20" in versions,
      "Versions lists each with its models, software and whether it fits: %s" % versions)
pane.get_by_role("tab", name="Readme").click()
pane.locator(".mods-readme").wait_for(timeout=15000)
check("Opens apps." in pane.locator(".mods-readme").inner_text() and mods_previews[:2] == ["appload", "readme"], "the README is read through this server: %s" % mods_previews)
pane.get_by_role("tab", name="Changes").click()
check(pane.get_by_role("link", name="example.com").get_attribute("href") == "https://example.com/CHANGES" and "changelog" not in mods_previews, "a changelog kept elsewhere is only a link")
page.remove_listener("request", note_elsewhere)
check(elsewhere == [], "the browser asked no other host: %s" % elsewhere)
shot("mods-tab")
# chosen mods gather in a bar; Install asks with the plan and what the tablet will do, and nothing runs before
appload_row.get_by_label("Choose AppLoad").check()
check("1 chosen" in page.locator(".k-selbar").inner_text(), "a chosen mod shows in the bar")
page.locator(".k-selbar").get_by_role("button", name="Install").click()
page.wait_for_selector("dialog .k-plan", timeout=15000)
dialog = " ".join(page.locator("dialog").inner_text().split())
check("Install xovi-extensions 19.0.1-r1 · appload needs it" in plan_text() and page.get_by_label("Also install Triple-tap").is_checked() and "restarts once at the end" in dialog and mods_ran == [] and link_ran == [],
      "the plan names what it brings, recommends Triple-tap, ticked, says the app restarts once, and nothing runs yet")
page.get_by_label("Also install Triple-tap").uncheck()
check("reMarkable UI may stop and start again while Vellum works: then restart it from Tools to load the change" in " ".join(page.locator("dialog").inner_text().split()),
      "without an extra, the dialog says Vellum may stop and start the app and to restart it to load the change")
page.get_by_label("Also install Triple-tap").check()
page.locator("dialog").get_by_role("button", name="Install", exact=True).click()
page.wait_for_selector("text=Installed appload, Triple-tap", timeout=15000)
check(mods_ran == ["add/appload?confirmed=add"] and link_ran == ["install-tripletap"] and mods_offers == [True],
      "confirmed, Vellum's mod installs first, then triple-tap: %s %s %s" % (mods_ran, link_ran, mods_offers))
page.unroute("**/actions/install-*")
# Upgrade all: one plan that names each mod and its versions, one run
page.get_by_role("button", name="Upgrade all").click()
page.wait_for_selector("dialog .k-plan", timeout=15000)
check("Upgrade tailscale 1.0-r0 to 2.0-r0" in plan_text(), "Upgrade all names each mod with its versions before it runs")
page.locator("dialog").get_by_role("button", name="Upgrade all").click()
page.wait_for_selector("dialog", state="detached", timeout=15000)
page.wait_for_timeout(300)
check(mods_ran[-1] == "upgrade/all?confirmed=upgrade", "confirmed, Upgrade all runs once: %s" % mods_ran[-1])
# removing two: one plan, one run; the tablet holds the rest back, and a press runs it later on the server
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
page.get_by_label("Choose xovi").check()
page.get_by_label("Choose tripletap").check()
page.locator(".k-selbar").get_by_role("button", name="Remove").click()
page.wait_for_selector("dialog .k-plan", timeout=15000)
dialog = " ".join(page.locator("dialog").inner_text().split())
check("Remove xovi, tripletap?" in dialog and "Remove xovi 2.0-r0 | Remove tripletap 2.0-r0" in plan_text() and "then restart it from Tools to load the change" in dialog, "one dialog names every mod it removes and what the tablet will do")
page.locator("dialog").get_by_role("button", name="Remove", exact=True).click()
page.wait_for_selector("text=try again in 7 minutes", timeout=15000)
check(mods_ran[-1] == "remove/xovi%2Ctripletap?confirmed=remove", "confirmed, the removals run as one action: %s" % mods_ran[-1])
page.get_by_role("button", name=re.compile(r"^Run tripletap at \d{1,2}:\d\d")).click()
page.wait_for_selector(".k-row:has-text('Runs at')", timeout=15000)
check(mods_queued == [("PUT", "queue?confirmed=remove", {"verb": "remove", "names": ["tripletap"], "seconds": 401})] and "Remove tripletap" in page.locator(".k-row", has_text="Runs at").first.inner_text(),
      "a press waits on the server for the rest, and the tab says when it runs: %s" % mods_queued)
page.locator(".k-row", has_text="Runs at").first.get_by_role("button", name="Cancel").click()
page.wait_for_selector(".k-row:has-text('when the tablet lets Vellum through')", state="detached", timeout=15000)
check(mods_queued[-1][:2] == ("DELETE", "queue"), "Cancel drops the waiting action")
# at 375 px the list fits the screen and the preview opens as a sheet
page.set_viewport_size({"width": 375, "height": 800})
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
check(page.evaluate("() => document.documentElement.scrollWidth <= 375") and page.locator(".k-pane").count() == 0, "at 375 px nothing runs off the screen and no pane shows before a mod is opened")
page.locator(".mods-row", has_text="The launcher for mod apps").get_by_role("button", name="Preview AppLoad").click()
page.wait_for_selector(".k-pane .mods-pv", timeout=15000)
check(page.evaluate("() => document.documentElement.scrollWidth <= 375"), "the preview opens as a sheet that fits")
shot("mods-tab-375")
page.locator(".k-pane").get_by_role("button", name="Close").click()
page.set_viewport_size({"width": 1280, "height": 800})
# Run when it can: with the tablet away, an update says why and waits on the server's queue, as exactly the mod the
# dialog names, confirmed by that dialog; Cancel takes it off the queue
queue_asks = []


def answer_queue(r):
    queue_asks.append((r.request.method, json.loads(r.request.post_data) if r.request.post_data else None))
    if r.request.method == "POST":
        return r.fulfill(status=200, content_type="application/json", body=json.dumps({"id": 7}))
    r.fulfill(status=200, content_type="application/json", body=json.dumps({"cancelled": True}))


page.route("**/ui/api/tablets/*/queue**", answer_queue)
mods_ready["body"] = json.dumps({**ready_base, "reachable": False, "goodTime": False, "reason": "Not now: the tablet is asleep or off the network."})
mods_ran.clear()
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
page.wait_for_timeout(500)
page.get_by_role("button", name="Upgrade all").click()
page.wait_for_selector("dialog .k-plan", timeout=15000)
away = " ".join(page.locator("dialog").inner_text().split())
check("asleep or away" in away and "Upgrade tailscale 1.0-r0 to 2.0-r0" in plan_text(), "an away tablet's dialog says why and still shows the plan: %s" % away)
page.locator("dialog").get_by_role("button", name="Run when it is back").click()
page.wait_for_selector("text=Queued: runs when it is back", timeout=15000)
check(queue_asks == [("POST", {"action": "mods:upgrade", "args": {"names": ["all"], "expect": ["tailscale"], "confirmed": "mods:upgrade"}, "when": "back"})] and mods_ran == [],
      "Run when it is back queues exactly the dialog's update, confirmed, and runs nothing now: %s" % queue_asks)
page.get_by_role("button", name="Cancel").first.click()
page.wait_for_timeout(500)
check(queue_asks[-1] == ("DELETE", None), "Cancel takes it off the queue: %s" % queue_asks)
# away, the plan can not be read from the tablet: an update asks with the server's last read, says so, and queues only
# the mod that list names; an install, whose plan needs the tablet, only says why
mods_away["on"] = True
errors_before_away = len(errors)
queue_asks.clear()
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
page.wait_for_timeout(500)
page.get_by_role("button", name="Upgrade all").click()
page.wait_for_selector("dialog .k-plan", timeout=15000)
stale = " ".join(page.locator("dialog").inner_text().split())
check("this list is from its last read" in stale and "reads the tablet again before it runs" in stale and plan_text() == "Upgrade tailscale 1.0-r0 to 2.0-r0",
      "an away tablet's update asks with its last read and says so: %s" % stale)
page.locator("dialog").get_by_role("button", name="Run when it is back").click()
page.wait_for_selector("text=Queued: runs when it is back", timeout=15000)
check(queue_asks == [("POST", {"action": "mods:upgrade", "args": {"names": ["tailscale"], "expect": ["tailscale"], "confirmed": "mods:upgrade"}, "when": "back"})],
      "from the last read, the queue gets only the mod that list names, never all: %s" % queue_asks)
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
# a removal from the last read is offered only when no other installed mod needs it: xovi is needed by appload's row
# only when installed, so here tripletap, which nothing needs, asks; xovi, which an installed mod needs, does not
page.get_by_label("Choose tripletap").check()
page.locator(".k-selbar").get_by_role("button", name="Remove").click()
page.wait_for_selector("dialog .k-plan", timeout=15000)
check(plan_text() == "Remove tripletap 2.0-r0" and "from its last read" in page.locator("dialog").inner_text(), "a removal nothing needs asks from the last read: %s" % plan_text())
page.locator("dialog").get_by_role("button", name="Cancel").click()
page.get_by_label("Choose tripletap").uncheck()
mods_tab["rows"][0] = mods_row("appload", "installed", "2.0-r0")
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
page.get_by_label("Choose xovi").check()
page.locator(".k-selbar").get_by_role("button", name="Remove").click()
page.wait_for_timeout(1500)
check(page.locator("dialog[open]").count() == 0, "a removal another installed mod needs is not asked from an older list, which can not show what it takes")
page.get_by_label("Choose xovi").uncheck()
mods_tab["rows"][0] = mods_row("appload", "none")
page.goto(base + "/tablet/" + device + "/mods")
page.wait_for_selector(".mods-row", timeout=15000)
page.get_by_label("Choose AppLoad").check()
page.locator(".k-selbar").get_by_role("button", name="Install").click()
page.wait_for_timeout(1500)
check(page.locator("dialog[open]").count() == 0 and queue_asks[1:] == [], "an install is not planned from an older list: no dialog, nothing queued")
mods_away["on"] = False
# the reads aborted above are the browser's own console lines, not the page's: only those are let go
errors[errors_before_away:] = [e for e in errors[errors_before_away:] if e != "Failed to load resource: net::ERR_TIMED_OUT"]
page.unroute("**/ui/api/tablets/*/queue**")
page.unroute("**/ui/api/tablets/*/readiness")
page.unroute("**/ui/api/mods**")
page.unroute("**/ui/api/tablets/*/update-plan**", plan_none)
