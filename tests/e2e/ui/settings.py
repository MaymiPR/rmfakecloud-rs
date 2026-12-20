# Settings: the server's update check, users, templates and fonts, screen share and the account.
# Run by ui.py in one namespace with the other areas, in its order: what an area before this one set up is here.

# the server's own update check, answered here without the network: the sidebar line, the commands, the switch
upd = {"auto": True, "checkedAt": 1700000000, "running": "1.1.0", "available": None, "commands": ["docker compose pull", "docker compose up -d"]}
upd_asked = []
def answer_updates(r):
    upd_asked.append((r.request.method, r.request.url.split("/ui/api/")[1], r.request.post_data))
    if r.request.method == "PUT":
        upd["auto"] = json.loads(r.request.post_data)["auto"]
    if r.request.method == "POST":
        upd["available"] = "1.2.0"
    r.fulfill(status=200, content_type="application/json", body=json.dumps(upd))
page.route("**/ui/api/admin/updates**", answer_updates)
# Settings is a page of folders: for an admin Users, Server and Drawing pages, then the person's own; each has a page
page.goto(base + "/settings")
hub = [t.split("\n")[0] for t in page.locator(".k-row .t").all_inner_texts()]
check(hub[:3] == ["Users", "Server", "Drawing pages"] and "Your account" in hub, "Settings lists Users, Server and Drawing pages: %s" % hub)
check(page.locator(".k-pagehead .k-lead, .k-pagehead p").count() == 0 and page.locator(".k-row .main .s").count() == 0,
      "Settings is names only: no sentence under the title or under a row")
page.locator("a.k-row", has_text="Server").first.click()
page.wait_for_url("**/settings/server", timeout=15000)
check(page.get_by_role("link", name="Settings").count() >= 1 and page.get_by_role("tab").count() == 0, "Server is a page of its own, with the way back to Settings")
page.get_by_text("Version 1.1.0").wait_for(timeout=15000)
updates = page.locator(".ob-group", has_text="Updates")
# the project and the release that runs, each in a tab of its own; the rail's line opens this page for an admin
outward = [(a.inner_text().strip(), a.get_attribute("href"), a.get_attribute("target"), a.get_attribute("rel")) for a in updates.locator("a[href^='https://github.com/']").all()]
check(sorted(outward) == [("1.1.0", "https://github.com/MaymiPR/rmfakecloud-rs/releases/tag/1.1.0", "_blank", "noopener noreferrer"), ("Source", "https://github.com/MaymiPR/rmfakecloud-rs", "_blank", "noopener noreferrer")],
      "Server's version opens its release and Source the project, each in a new tab: %s" % outward)
rail_line = page.locator(".rail a.server-top")
check(rail_line.count() == 1 and rail_line.get_attribute("href").endswith("/settings/server") and page.locator(".rail .server-line a[target]").count() == 0,
      "for an admin the rail's server line opens Settings, Server: %s" % rail_line.get_attribute("href"))
check(page.locator(".rail .server-dot.up").count() == 1 and page.locator(".server-update").count() == 0 and updates.locator("pre").count() == 0, "no update: a green dot, no link to the updates and no commands")
updates.get_by_role("button", name="Check for updates").click()
updates.get_by_text("Update available: 1.2.0").wait_for(timeout=15000)
# an update turns the rail's dot blue: no sentence in the rail, the words stay; the line opens the Updates tab and
# its name and tip say the newer version
page.locator(".rail .server-dot.update").wait_for(timeout=15000)
line = page.locator(".rail a.server-update")
check(line.get_attribute("href").endswith("/settings/server#updates") and "Update available: 1.2.0" in line.get_attribute("aria-label")
      and line.inner_text().replace("\n", " ").strip().startswith("Server Online v") and "Update available" not in page.locator(".rail").inner_text(),
      "an update makes the rail's dot blue, with no sentence: the line opens the Updates tab and names the version: %r" % line.inner_text())
check(updates.get_by_label("Update steps").inner_text() == "docker compose pull\ndocker compose up -d", "an update shows the two lines to run on the host")
page.context.grant_permissions(["clipboard-read", "clipboard-write"])
updates.get_by_role("button", name="Copy").click()
copied = page.evaluate("navigator.clipboard.readText()").replace("\r\n", "\n")
check(copied == "docker compose pull\ndocker compose up -d", "Copy puts the two commands on the clipboard: %r" % copied)
updates.get_by_role("switch", name="Check automatically").click()
page.wait_for_timeout(300)
check(("PUT", "admin/updates", '{"auto":false}') in upd_asked, "the switch turns the automatic check off: %s" % upd_asked)
page.unroute("**/ui/api/admin/updates**")
# the server's own answer again: nothing checked here, so no update and no commands on the page
page.reload()
page.get_by_text("Version 1.1.0").wait_for(timeout=15000)
# the S3 backup: no line on a server without a bucket; with one, one sentence of what the bucket holds, and the
# files the last pass could not copy with their error folded under Details
check(page.locator("#backup").count() == 0, "a server without a bucket shows no backup line")
backup_state = {"scope": "documents", "lastPass": None, "failed": 0, "error": None}
page.route("**/ui/api/admin/backup", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps(backup_state)))
page.reload()
page.locator("#backup").wait_for(timeout=15000)
said = page.locator("#backup").inner_text()
check("Backup: documents and accounts only." in said and "Storage passwords are copied unencrypted." in said and "RM_S3_PASSPHRASE" in said and "Documents only" in said,
      "without a passphrase the line says what the bucket leaves out, with its status: %r" % said)
backup_state.update({"scope": "wrongPassphrase"})
page.reload()
page.locator("#backup").get_by_text("The passphrase does not match the bucket.").wait_for(timeout=15000)
check("Wrong passphrase" in page.locator("#backup").inner_text(), "a wrong passphrase says so in its status")
backup_state.update({"scope": "everything", "lastPass": "2026-01-01T00:00:00Z", "failed": 2, "error": "queue.json: s3 PUT: 503"})
page.reload()
page.locator("#backup").get_by_text("Backup: everything, encrypted.", exact=False).wait_for(timeout=15000)
said = page.locator("#backup").inner_text()
check("Encrypted" in said and "Last copied" in said and "2 files were not copied." in said and "503" not in page.locator("#backup summary").inner_text(), "a failed pass names how many files, its error under Details: %r" % said)
page.locator("#backup summary", has_text="Details").click()
page.locator("#backup pre", has_text="503").wait_for(timeout=15000)
page.unroute("**/ui/api/admin/backup")
# the older address of the Users tab opens the Users page
page.goto(base + "/settings/server#users")
page.wait_for_url("**/settings/users", timeout=15000)
page.wait_for_selector("tr:has-text('test')", timeout=15000)
check(True, "admin page lists the user")
page.get_by_role("button", name="Add user").click()
page.locator("dialog input[name=userid]").fill("guest")
page.locator("dialog input[name=email]").fill("guest@example.com")
page.locator("dialog input[name=newPassword]").fill("guestpass")
page.locator("dialog").get_by_role("button", name="Add user").click()
page.wait_for_selector("tr:has-text('guest')", timeout=15000)
# the whole email shows, never cut with dots: on one line while it fits, else broken after the @ or before a dot and
# never inside a word; in a narrow window, where its column is hidden, under the person's name
row_action("guest", "Edit")
page.locator("dialog input[name=email]").fill("a.rather.long.address.for.a.narrow.window@example.com")
page.locator("dialog").get_by_role("button", name="Save changes").click()
page.wait_for_selector("tr:has-text('a.rather.long.address.for.a.narrow.window@example.com')", timeout=15000)
whole = """(sel) => { const e = [...document.querySelectorAll(sel)].find((c) => c.textContent.includes('narrow.window')); if (!e || !e.offsetParent) return null;
  const s = getComputedStyle(e); const lines = new Set([...e.querySelectorAll('span')].map((p) => Math.round(p.getBoundingClientRect().top)));
  // each piece of the address is on one line: no word is broken inside
  const whole = [...e.querySelectorAll('span')].every((p) => p.getClientRects().length === 1);
  return {text: e.textContent, cut: s.textOverflow === 'ellipsis' && e.scrollWidth > e.clientWidth, lines: lines.size, whole}; }"""
seen = {}
for w in (1600, 1280, 900, 800, 375):
    page.set_viewport_size({"width": w, "height": 800})
    page.wait_for_timeout(250)
    seen[w] = page.evaluate(whole, "td.cell-email") or page.evaluate(whole, ".email-under")
address = "a.rather.long.address.for.a.narrow.window@example.com"
check(all(v and v["text"] == address and not v["cut"] and v["whole"] for v in seen.values()),
      "at 1600, 1280, 900, 800 and 375 px the whole email shows, broken only between its parts: %s" % seen)
check(seen[1600]["lines"] == 1 and seen[1280]["lines"] == 1, "in a wide window the email is one line: %s" % seen[1600])
page.set_viewport_size({"width": 1280, "height": 800})
# on a phone a row that opens a page keeps its chevron on its own line, beside its words
page.set_viewport_size({"width": 375, "height": 812})
page.goto(base + "/settings")
nav_row = page.locator("a.k-row", has=page.locator(".t", has_text=re.compile("^Your account$")))
nav_row.wait_for(timeout=15000)
row_box, chev_box = nav_row.bounding_box(), nav_row.locator(".k-chev").bounding_box()
check(chev_box["y"] < row_box["y"] + row_box["height"] / 2 and chev_box["x"] > row_box["x"] + row_box["width"] - 60,
      "on a phone a row's chevron stays on its line, at its end: %s in %s" % (chev_box, row_box))
page.set_viewport_size({"width": 1280, "height": 800})
page.goto(base + "/settings/users")
page.wait_for_selector("tr:has-text('guest')", timeout=15000)
# a page for admins, opened by someone who is not one: it says so, and they stay signed in
guest_ctx = browser.new_context(viewport={"width": 1280, "height": 800})
guest_page = guest_ctx.new_page()
guest_page.goto(base + "/login")
guest_page.locator("#username").fill("guest")
guest_page.locator("#password").fill("guestpass")
guest_page.locator("button[type=submit]").click()
guest_page.wait_for_url(re.compile(r".*/(documents|tablet|settings|glance).*"), timeout=15000)
guest_page.goto(base + "/settings/users")
guest_page.get_by_text("Only admins see this page").wait_for(timeout=15000)
check(guest_page.get_by_role("link", name="Your settings").get_attribute("href") == "/settings" and "/login" not in guest_page.url,
      "an admin page opened by someone else says only admins see it, and they stay signed in: %s" % guest_page.url)
guest_ctx.close()
row_action("guest", "Make admin")
page.locator("dialog").get_by_role("button", name="Make admin").click()
page.wait_for_function("() => [...document.querySelectorAll('tr')].some(r => r.innerText.includes('guest') && r.innerText.includes('Admin'))", timeout=15000)
check(True, "a user is added and made admin")
shot("admin")
# the user name can be changed; the password and role travel along
row_action("guest", "Edit")
page.locator("dialog input[name=userid]").fill("visitor")
page.locator("dialog").get_by_role("button", name="Save changes").click()
page.locator("dialog").get_by_role("button", name="Rename user").click()
page.wait_for_selector("tr:has-text('visitor')", timeout=15000)
check("Admin" in row("visitor").inner_text() and "a.rather.long.address.for.a.narrow.window@example.com" in row("visitor").inner_text(), "a user is renamed and keeps role and email")
other = p.request.new_context()
r = other.post(base + "/ui/api/login", data={"email": "visitor", "password": "guestpass"})
old = other.post(base + "/ui/api/login", data={"email": "guest", "password": "guestpass"})
check(r.status == 200 and old.status != 200, "the renamed user signs in with the new name only")
other.dispose()
row_action("visitor", "Delete user")
page.locator("dialog").get_by_role("button", name="Delete user").click()
page.wait_for_function("() => ![...document.querySelectorAll('tr')].some(r => r.innerText.includes('visitor'))", timeout=15000)
check(True, "a user is deleted")
# page templates: a .template file is added, listed and removed; a file that is not one is refused
# templates and fonts serve every tablet, so they have one tab here: fetched from a linked tablet, or added by hand
page.goto(base + "/settings/drawing")
# the templates and the fonts are two folders, closed until one is opened to its whole list
page.wait_for_selector("button.ob-nav:has-text('0 templates')", timeout=15000)
folders = [t.split("\n")[0] for t in page.locator(".ob-group", has_text="On this server").locator("button.ob-nav").all_inner_texts()]
check(folders == ["Page templates", "Fonts"] and "The free fonts" in page.locator("button.ob-nav", has_text="Fonts").inner_text() and page.locator("table").count() == 0,
      "the tab has two folders, closed, with their counts: %s" % folders)
check(page.get_by_role("tab", name="Page templates").count() == 0 and page.get_by_role("tab", name="Fonts", exact=True).count() == 0, "templates and fonts share one tab")
from_tablet = page.locator(".ob-group", has_text="From a tablet")
from_tablet.wait_for(timeout=15000)
check(page.locator("pre").count() == 0 and (from_tablet.get_by_text("No tablet is linked").count() == 1 or from_tablet.get_by_role("button", name="templates").count() == 1), "the tab fetches from a linked tablet, or says none is linked, with no command: %s" % from_tablet.inner_text())
import json, os, tempfile
tmp = tempfile.mkdtemp()
good = os.path.join(tmp, "E2E Lines.template")
with open(good, "w") as f:
    json.dump({"orientation": "portrait", "constants": [{"pitch": 70}], "items": [{"type": "group",
               "boundingBox": {"x": 0, "y": 140, "width": "templateWidth", "height": "pitch"}, "repeat": {"rows": "down"},
               "children": [{"type": "path", "data": ["M", 0, 0, "L", "parentWidth", 0]}]}]}, f)
broken = os.path.join(tmp, "Broken.template")
with open(broken, "w") as f:
    f.write("not a template")
page.locator("button.ob-nav", has_text="Page templates").click()
page.wait_for_selector("text=No templates added yet", timeout=15000)
page.locator("input[type=file][accept='.template']").set_input_files([good, broken])
page.wait_for_selector("tr:has-text('E2E Lines')", timeout=15000)
# back: the folder row counts it
page.locator(".folder-head").get_by_role("button", name="Drawing pages").click()
page.wait_for_selector("button.ob-nav:has-text('1 template')", timeout=15000)
page.locator("button.ob-nav", has_text="Page templates").click()
page.wait_for_selector("tr:has-text('E2E Lines')", timeout=15000)
check(True, "an added template is listed, and its folder counts it")
page.wait_for_selector("text=Broken.template", timeout=15000)
check(page.locator("tr", has_text="Broken").count() == 0, "a file that is not a template is refused and named")
listed = page.evaluate("async () => (await (await fetch('/ui/api/templates')).json()).templates.map(t => t.name)")
check(listed == ["E2E Lines"], "the server keeps the template: %s" % listed)
row("E2E Lines").get_by_role("button", name="Remove E2E Lines").click()
page.locator("dialog").get_by_role("button", name="Remove").click()
page.wait_for_selector("text=No templates added yet", timeout=15000)
check(True, "a template is removed")
# files dropped on the tab are added; what is not a .template file in a dropped folder is left out
dropped = page.evaluate("""async (text) => {
    const dt = new DataTransfer();
    dt.items.add(new File([text], 'E2E Grid.template'));
    dt.items.add(new File([text], 'E2E Dots.template'));
    dt.items.add(new File(['x'], 'notes.txt'));
    const zone = document.querySelector('.template-drop');
    zone.dispatchEvent(new DragEvent('dragover', {bubbles: true, cancelable: true, dataTransfer: dt}));
    await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 50)));
    const hint = !!document.querySelector('.template-drop.over');
    zone.dispatchEvent(new DragEvent('drop', {bubbles: true, cancelable: true, dataTransfer: dt}));
    return hint;
}""", open(good).read())
check(dropped, "dragging over the templates tab shows where to drop")
page.wait_for_selector("tr:has-text('E2E Grid')", timeout=15000)
page.wait_for_selector("tr:has-text('E2E Dots')", timeout=15000)
listed = page.evaluate("async () => (await (await fetch('/ui/api/templates')).json()).templates.map(t => t.name)")
check(listed == ["E2E Dots", "E2E Grid"], "dropped templates are added: %s" % listed)
for n in ("E2E Dots", "E2E Grid"):
    row(n).get_by_role("button", name="Remove " + n).click()
    page.locator("dialog").get_by_role("button", name="Remove").click()
    page.wait_for_function("(n) => ![...document.querySelectorAll('tr')].some(r => r.innerText.includes(n))", arg=n, timeout=15000)
# a long list, sorted by name, gets a filter box
page.evaluate("""async (text) => {
    const dt = new DataTransfer();
    for (let i = 13; i >= 1; i--) dt.items.add(new File([text], 'E2E ' + String(i).padStart(2, '0') + '.template'));
    document.querySelector('.template-drop').dispatchEvent(new DragEvent('drop', {bubbles: true, cancelable: true, dataTransfer: dt}));
}""", open(good).read())
page.wait_for_selector("tr:has-text('E2E 13')", timeout=15000)
names = [t.split("\t")[0].strip() for t in page.locator("tbody tr").all_inner_texts()]
check(names == ["E2E %02d" % i for i in range(1, 14)], "the whole list is sorted by name: %s" % names)
page.get_by_label("Filter the templates").fill("07")
check(page.locator("tbody tr").count() == 1 and "1 of 13" in page.locator("thead").inner_text(), "a long list has a filter box")
page.evaluate("async () => { for (let i = 1; i <= 13; i++) await fetch('/ui/api/templates/' + encodeURIComponent('E2E ' + String(i).padStart(2, '0')), {method: 'DELETE'}); }")
page.locator(".folder-head").get_by_role("button", name="Drawing pages").click()
page.wait_for_selector("button.ob-nav:has-text('0 templates')", timeout=15000)
# the fonts, in their own folder: none of the owner's own on a new server; a font of reMarkable Sans is added
# and says which face it sets, another font is refused, and a font is removed. A free font renamed as the owner's
# copy stands in for one: no reMarkable font is used.
page.locator("button.ob-nav", has_text="Fonts").click()
page.wait_for_selector("text=No fonts of your own", timeout=15000)
folder = page.evaluate("async () => (await (await fetch('/ui/api/fonts')).json()).folder")
check(folder.endswith("fonts") and folder in page.inner_text("main"), "the fonts tab names the folder: %s" % folder)
import shutil
plex = os.path.join(os.path.dirname(__file__), "..", "fixtures", "fonts", "IBMPlexSans-Medium.ttf")
own = os.path.join(tmp, "reMarkableSans-Regular.ttf")
other = os.path.join(tmp, "Other-Regular.ttf")
shutil.copy(plex, own)
shutil.copy(plex, other)
page.locator("input[type=file][accept='.ttf,.otf,.ttc']").set_input_files([own, other])
page.wait_for_selector("tr:has-text('reMarkableSans-Regular.ttf')", timeout=15000)
check("Sans" in row("reMarkableSans-Regular.ttf").inner_text(), "an added font says which face it sets")
page.wait_for_selector("text=Other-Regular.ttf: not a font of reMarkable", timeout=15000)
check(page.locator("tr", has_text="Other-Regular").count() == 0, "a font that is no face typed text uses is refused and named")
listed = page.evaluate("async () => (await (await fetch('/ui/api/fonts')).json()).files")
check(listed == [{"file": "reMarkableSans-Regular.ttf", "face": "Sans"}], "the server keeps the font: %s" % listed)
row("reMarkableSans-Regular.ttf").get_by_role("button", name="Remove reMarkableSans-Regular.ttf").click()
page.locator("dialog").get_by_role("button", name="Remove").click()
page.wait_for_selector("text=No fonts of your own", timeout=15000)
check(True, "a font is removed")
page.goto(base + "/settings/server#log")
page.wait_for_selector("pre", timeout=15000)
check("level=" in page.inner_text("pre"), "admin page shows the server log")
page.context.grant_permissions(["clipboard-read", "clipboard-write"])
page.get_by_role("button", name="Copy all").click()
page.wait_for_selector("text=/Copied \\d+ lines/", timeout=15000)
copied = page.evaluate("() => navigator.clipboard.readText()")
# the clipboard on Windows ends lines with \r\n
check(copied.replace("\r\n", "\n").strip() == page.inner_text("pre").strip(), "Copy all puts the whole log on the clipboard")
# over plain http at the server's address the browser has no clipboard API: Copy all still copies, the older way
page.evaluate("() => { window.__copied = null; Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true }); document.execCommand = (c) => { window.__copied = c === 'copy' ? document.activeElement.value : null; return c === 'copy'; }; }")
page.get_by_role("button", name="Copy all").click()
page.wait_for_function("() => window.__copied !== null", timeout=5000)
check(page.evaluate("() => window.__copied").strip() == page.inner_text("pre").strip(), "without the clipboard API (plain http), Copy all still copies the log")
page.reload()

page.goto(base + "/screenshare")
page.wait_for_selector("h1:has-text('Screen share')", timeout=15000)
check(True, "screen share page opens")
# Screen share: no explaining sentence under the title; the waiting line is a kit notice that says what to do
share = page.locator(".page").first
check(share.locator(".page-head p").count() == 0 and "Start Screen share on it" in share.locator(".k-notice").first.inner_text()
      and "screenshare session" not in share.inner_text(),
      "screen share has a name only and a waiting notice that says what to do: %r" % share.locator(".k-notice").first.inner_text())
page.goto(base + "/account")
page.wait_for_url("**/settings/account", timeout=15000)
page.get_by_role("button", name="Change password").wait_for(timeout=15000)
# Your account: the two new passwords must match before Change password can be pressed; Sign out asks first. The look
# is set in Settings itself, and the bar over the page has no button for it
page.get_by_label("Current password").fill("testpass")
page.get_by_label("New password", exact=True).fill("one-password")
page.get_by_label("New password again").fill("another")
check(page.get_by_role("button", name="Change password").is_disabled() and page.get_by_text("The two new passwords are not the same.").count() == 1,
      "two new passwords that differ are said, and Change password waits")
page.get_by_label("New password again").fill("")
check(page.get_by_role("button", name="Look").count() == 0 and page.get_by_role("button", name=re.compile("^Theme")).count() == 0, "Your account and the bar have no look button")
page.goto(base + "/settings")
page.get_by_role("button", name="Look").click()
page.get_by_role("option", name="Dark").click()
check(page.evaluate("document.documentElement.dataset.theme") == "dark" and page.evaluate("localStorage.getItem('theme')") == "dark", "Look in Settings sets dark, kept in this browser")
page.get_by_role("button", name="Look").click()
page.get_by_role("option", name="Same as this device").click()
check(page.evaluate("document.documentElement.dataset.theme") is None and page.evaluate("localStorage.getItem('theme')") is None, "Same as this device forgets the choice")
page.goto(base + "/settings/account")
page.get_by_role("button", name="Change password").wait_for(timeout=15000)
page.locator(".k-row", has_text="On this browser.").get_by_role("button", name="Sign out").click()
page.locator("dialog").get_by_role("button", name="Cancel").click()
check(page.url.endswith("/settings/account"), "Sign out asks first, and Cancel keeps you signed in")
