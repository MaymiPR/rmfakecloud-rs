# Connections: the cloud sign-ins, the NAS, Obsidian, Paprika and the mods.
# Run by ui.py in one namespace with the other areas, in its order: what an area before this one set up is here.

page.goto(base + "/integrations?oauth_error=the%20provider%20says%3A%20no")
page.wait_for_selector("text=Could not connect: the provider says: no", timeout=15000)
check(page.url.endswith("/connections"), "coming back from a refused sign-in, at the old address, shows why and tidies the address")


def conn(name):
    # a connection's row in the list: a link to its own page
    return page.locator(".cn-list .k-row", has_text=name).first


def add(name):
    # Add a connection is a page of kinds; each kind opens its own setup page
    page.goto(base + "/connections/add")
    page.locator(".k-kind", has_text=name).first.click()
    page.wait_for_url("**/connections/add/*", timeout=15000)
    page.wait_for_selector(".k-pagehead h1", timeout=15000)
    # what the page reads first (whether the server has an app for a cloud kind) is in
    page.wait_for_function("() => !document.querySelector('.k-group[role=status]')", timeout=15000)


page.get_by_role("link", name="Add a connection").first.click()
page.wait_for_url("**/connections/add", timeout=15000)
kinds = page.locator(".k-kind b").all_inner_texts()
check([page.locator(".k-kind", has_text=n).first.locator("svg[data-brand]").get_attribute("data-brand") for n in ("Obsidian", "Paprika")] == ["rmobsidian", "rmpaprika"],
      "Obsidian and Paprika show their projects' own icons among the kinds")
check(len(kinds) >= 12 and "Mods" in kinds and "Obsidian" in kinds and "Paprika" in kinds, "Add a connection shows every kind as a tile, Mods too for an admin: %s" % kinds)
check(not [k for k in kinds if "inbox" in k or "files" in k.lower()], "the vault inbox is gone and the vault under Import files is a switch on the Obsidian page, not a kind")
add("A folder on this server")
page.locator("input[name=name]").fill("Shelf")
page.locator("input[name=path]").fill("/tmp")
page.get_by_role("button", name="Save", exact=True).click()
page.wait_for_selector(".k-result.failed", timeout=15000)
check(".userprofile" in page.inner_text(".k-result.failed") and page.get_by_role("button", name="Try again").count() == 1,
      "a refused connection says why where Save was, and offers Try again")
add("FTP")
check(page.locator(".k-result").count() == 0, "another kind starts clean")
check(page.locator("input[type=checkbox][aria-label='Accept an invalid TLS certificate']").count() == 1, "an FTP connection can accept a self-signed certificate")
check(page.locator(".k-setup-steps > li").count() == 3 and page.locator(".k-setup-steps > li h3").first.inner_text() == "Where is it?" and page.locator(".k-setup-steps > li").last.get_by_role("button", name="Save").count() == 1, "a form kind is set up in numbered steps, Save in the last")
add("Dropbox")
check(page.get_by_role("button", name="Connect", exact=True).count() == 1, "Dropbox is connected by signing in when the server has an app")
page.get_by_role("button", name="Connect", exact=True).click()
page.wait_for_selector(".k-result.failed", timeout=15000)
check("name" in page.inner_text(".k-result.failed"), "without a name it says to give one, and goes nowhere")
add("Google Drive")
guide = page.locator(".cn-guide")
check(guide.locator(".k-setup-steps > li").count() == 3 and guide.locator(".cn-sub li").count() >= 4 and "/ui/api/integrations/oauth/callback" in guide.inner_text(), "without an app the page walks the administrator through the setup")
check(page.get_by_role("button", name="Connect", exact=True).count() == 0 and "once the server has these lines" in page.inner_text(".page"),
      "and it offers no Connect yet, saying when it will")
sent = []
def note_sent(r):
    if r.method != "GET":
        sent.append(r.url)
page.on("request", note_sent)
guide.locator("input[name=setup-id]").fill("my-client-id")
lines = guide.locator("pre").inner_text()
check(lines == "RM_GOOGLE_CLIENT_ID=my-client-id\nRM_GOOGLE_CLIENT_SECRET=CHANGE_ME", "the keys typed fill in the .env lines to copy")
check(not sent, "and they are not sent to the server")
page.remove_listener("request", note_sent)
shot("integration-setup")
add("Slack")
check(page.locator("input[name=accesstoken]").count() == 1 and page.locator("input[name=channel]").count() == 1, "Slack asks for a bot token and a channel")
page.set_viewport_size({"width": 375, "height": 800})
add("SMB")
wide = page.evaluate("() => document.documentElement.scrollWidth")
check(wide <= 375, "a setup page fits a 375 px phone: %d" % wide)
shot("connection-setup-phone")
page.goto(base + "/connections/add")
wide = page.evaluate("() => document.documentElement.scrollWidth")
check(wide <= 375, "Add a connection fits a 375 px phone: %d" % wide)
shot("connection-kinds-phone")
page.goto(base + "/connections")
page.wait_for_selector(".k-pagehead h1", timeout=15000)
squeezed = page.evaluate("() => [...document.querySelectorAll('.k-row .main')].filter((m) => m.getBoundingClientRect().width < 150).length")
check(squeezed == 0, "on a phone no row squeezes its text: %d" % squeezed)
check("Each shows in the tablet" not in page.inner_text("main"), "Connections has no sentence under its list")
page.set_viewport_size({"width": 1280, "height": 800})
add("Obsidian")
check(page.locator("input[name=name]").count() == 0 and page.locator(".k-setup-steps > li").count() == 3, "an Obsidian vault is connected with LiveSync's setup link, in three steps")
page.locator("textarea[name=setupuri]").fill("https://example.com/not-a-setup-uri")
page.get_by_role("button", name="Connect", exact=True).click()
try:
    page.wait_for_selector(".k-result.failed:has-text('not a LiveSync setup URI')", timeout=15000)
    check(True, "a wrong setup URI says what is wrong")
except Exception:
    check(False, "a wrong setup URI says what is wrong: " + " | ".join(page.locator(".k-result").all_inner_texts()))
# the Obsidian page's groups open one at a time: open the one named, if it is closed
def ob_open(fid):
    head = page.locator("#%s .k-foldg-head" % fid)
    if head.get_attribute("aria-expanded") != "true":
        head.click()
    return page.locator("#" + fid)


if os.environ.get("E2E_OBSIDIAN_URI"):
    # with a vault to connect to (tests/livesync): the whole page
    page.locator("textarea[name=setupuri]").fill(os.environ["E2E_OBSIDIAN_URI"])
    page.locator("input[name=setuppass]").fill(os.environ.get("E2E_OBSIDIAN_PASS", ""))
    page.get_by_role("button", name="Try again").click()
    page.wait_for_url("**/connections/obsidian", timeout=30000)
    page.wait_for_selector("text=Pause everything", timeout=60000)
    check(page.locator(".places a:has-text('Obsidian')").count() == 0, "a connected vault opens its settings in Connections, with no tab of its own")
    page.wait_for_selector(".ob-now .k-dot.ok", timeout=60000)
    check(True, "the first sync reports how it went")
    shot("obsidian")
    gone = page.evaluate("async () => (await fetch('/ui/api/obsidian/fold')).status")
    check(gone == 404, "there is no fold to offer: the one-time move of the old layout is gone (" + str(gone) + ")")
    check(page.get_by_role("switch", name="Vault under Import files").is_checked(), "a vault just connected shows under Import files")
    listed = "async () => (await (await fetch('/ui/api/integrations')).json()).filter((i) => i.Provider === 'obsidianfiles').length"
    check(page.evaluate(listed) == 1, "a vault just connected is one storage integration for the reMarkable")
    page.get_by_role("switch", name="Pause everything").check()
    page.wait_for_selector(".ob-now .k-status:has-text('Paused')", timeout=60000)
    check(True, "pausing shows at once")
    page.get_by_role("switch", name="Pause everything").uncheck()
    page.get_by_role("button", name="Choose folders").first.click()
    page.wait_for_selector("dialog .ob-tree", timeout=15000)
    check(page.locator("dialog .ob-tree-row").count() >= 1, "the folders to send are chosen in a tree")
    page.locator("dialog").get_by_role("button", name="Cancel").click()
    page.goto(base + "/connections")
    page.wait_for_selector(".cn-list", timeout=15000)
    check(page.locator(".cn-list .k-row").count() == 1, "the vault under Import files has no row of its own in Connections")
    conn("Obsidian").click()
    page.wait_for_url("**/connections/obsidian", timeout=15000)
    check(True, "the Obsidian row in Connections opens its settings")
    page.get_by_role("switch", name="Vault under Import files").click()
    page.wait_for_function("async () => !(await (await fetch('/ui/api/obsidian')).json()).importFiles", timeout=15000)
    check(True, "the vault leaves Import files with its switch")
    check(page.locator("#ob-menu").count() == 0 and page.get_by_role("button", name="New config.qml").count() == 0,
          "the page has no Menu entries group and no config.qml to download: the patches row is the one way")
    page.goto(base + "/connections/obsidian/vault")
    page.wait_for_selector("#ob-advanced .k-foldg-head[aria-expanded=true]", timeout=30000)
    check(True, "the old address of Advanced opens the page with Advanced open")
    page.get_by_role("button", name="Disconnect").click()
    page.locator("dialog").get_by_role("button", name="Disconnect").click()
    page.wait_for_url("**/connections", timeout=15000)
    page.wait_for_timeout(500)
    check(page.locator(".cn-list [data-kind=obsidian]").count() == 0 and page.evaluate(listed) == 0, "the vault is disconnected, and leaves Import files")
add("Messaging webhook")
page.locator("input[name=name]").fill("Shelf")
page.locator("input[name=endpoint]").fill("https://hooks.example.com/abc")
page.get_by_role("button", name="Save", exact=True).click()
page.wait_for_url("**/connections", timeout=15000)
page.wait_for_selector(".cn-list .k-row:has-text('Shelf')", timeout=15000)
check("Messaging webhook" in conn("Shelf").inner_text(), "a connection is added and listed")
shot("integrations")
check(conn("Shelf").get_by_role("button").count() == 0 and "/connections/item/" in conn("Shelf").get_attribute("href"), "a row is a link to its own page, with no buttons of its own")
conn("Shelf").click()
page.wait_for_url("**/connections/item/*", timeout=15000)
page.wait_for_selector("input[name=endpoint]", timeout=15000)
check(page.locator("input[name=endpoint]").input_value() == "https://hooks.example.com/abc", "its page shows its settings as saved")
page.locator("input[name=name]").fill("Shelf two")
page.get_by_role("button", name="Save", exact=True).click()
page.wait_for_selector(".k-result:has-text('Saved')", timeout=15000)
page.wait_for_selector("h1:has-text('Shelf two')", timeout=15000)
check(True, "Save keeps a change and the page shows it")
page.locator("input[name=name]").fill("Shelf")
check(page.get_by_role("button", name="Save", exact=True).count() == 1, "an edit after a save offers Save again")
page.get_by_role("button", name="Save", exact=True).click()
page.wait_for_selector("h1:has-text('Shelf')", timeout=15000)
page.locator(".cn-remove").get_by_role("button", name="Remove").click()
page.get_by_text('Remove "Shelf"?').wait_for(timeout=15000)
check(page.evaluate("() => document.activeElement && document.activeElement.textContent") == "Cancel", "Remove asks first, with Cancel focused")
page.locator("dialog").get_by_role("button", name="Remove").click()
page.wait_for_url("**/connections", timeout=15000)
page.wait_for_selector("text=No connections yet", timeout=15000)
check(True, "a connection is removed")
# a NAS share: Test and save says plainly why it cannot connect and saves nothing; the password never comes back
add("SMB")
check("It saves only when the test works." in page.inner_text("main") and page.get_by_role("button", name="Save", exact=True).count() == 0,
      "a NAS is tested before it is saved, with one button")
page.locator("input[name=address]").fill("127.0.0.1:1")
page.locator("input[name=share]").fill("books")
page.locator("input[name=username]").fill("reader")
page.locator("input[name=password]").fill("CHANGE_ME")
page.locator("input[name=name]").fill("Books")
page.get_by_role("button", name="Test and save").click()
page.wait_for_selector(".k-result.failed", timeout=30000)
tested = page.inner_text(".k-result.failed")
check("Can not connect" in tested and "refuses the connection" in tested, "Test and save says that the NAS refuses the connection: " + tested)
check("Books" not in page.evaluate("async () => await (await fetch('/ui/api/integrations')).text()") and "/connections/add/smb" in page.url,
      "and saves nothing while it can not connect")
# one saved while it worked, that can not connect now
r = page.request.post(base + "/ui/api/integrations", headers={"Content-Type": "application/json", "X-RM-Request": "test"},
                      data=json.dumps({"provider": "smb", "name": "Books", "address": "127.0.0.1:1", "share": "books", "username": "reader", "password": "CHANGE_ME"}))
check(r.ok, "a NAS is saved through the server: %s %s" % (r.status, r.text()[:200]))
page.goto(base + "/connections")
page.wait_for_selector(".cn-list .k-row:has-text('Books')", timeout=15000)
nas_listed = page.evaluate("async () => await (await fetch('/ui/api/integrations')).text()")
check("CHANGE_ME" not in nas_listed and '"PasswordSet":true' in nas_listed, "a NAS's password is kept on the server and only said to be set")
# the saved NAS is checked by itself as the list loads: its row says why it cannot connect
page.wait_for_selector(".cn-list .k-row:has-text('Books') .cn-reason", timeout=30000)
check("Can not connect" in conn("Books").inner_text() and "refuses the connection" in conn("Books").inner_text(),
      "the saved NAS is checked as the list loads and its row says why it cannot connect: " + conn("Books").inner_text())
page.reload()
page.wait_for_selector(".cn-list .k-row:has-text('Books') .cn-reason", timeout=30000)
check("Not checked yet" not in conn("Books").inner_text() and "refuses the connection" in conn("Books").inner_text(),
      "the saved NAS is checked again when the page opens, without a press on Test")
conn("Books").click()
page.wait_for_url("**/connections/item/*", timeout=15000)
page.wait_for_selector("input[name=password]", timeout=15000)
check(page.locator("input[name=password]").input_value() == "" and "Saved" in (page.locator("input[name=password]").get_attribute("placeholder") or ""),
      "its page says the password is saved without showing it")
page.wait_for_selector(".k-notice.bad", timeout=30000)
check("refuses the connection" in page.inner_text(".k-notice.bad"), "its page says at the top why it can not connect")
checks = []
def note_nas_check(q):
    if q.url.endswith("/smb/check"):
        checks.append(q.url)
page.on("request", note_nas_check)
page.locator(".k-notice.bad").get_by_role("button", name="Test again").click()
page.wait_for_timeout(1500)
check(len(checks) == 1 and page.locator(".k-notice.bad").count() == 1, "Test again checks the NAS once more and still says why: %s" % checks)
page.remove_listener("request", note_nas_check)
shot("connection-nas")
# saved for another share with the password left empty: refused, so the saved one never goes to another place
import json as _json
books = [i for i in _json.loads(nas_listed) if i.get("Name") == "Books"][0]
moved = {k.lower(): v for k, v in books.items() if isinstance(v, (str, bool))}
moved.update({"share": "elsewhere", "password": ""})
r = page.request.put(base + "/ui/api/integrations/" + books["ID"], data=_json.dumps(moved), headers={"Content-Type": "application/json", "X-RM-Request": "test"})
check(r.status == 400 and "type the password" in r.text(), "a NAS saved for another share with an empty password is refused: %s %s" % (r.status, r.text()[:200]))
page.locator(".cn-remove").get_by_role("button", name="Remove").click()
page.get_by_text('Remove "Books"?').wait_for(timeout=15000)
page.locator("dialog").get_by_role("button", name="Remove").click()
page.wait_for_url("**/connections", timeout=15000)
page.wait_for_selector("text=No connections yet", timeout=15000)

# the Obsidian page with a vault's answer put in its place (no vault is needed)
vault = {"connected": True, "busy": False, "error": None, "heartbeat": "", "importFiles": False,
         "vault": {"database": "notes", "address": "https://couch.example.com", "encrypted": False, "hiddenPaths": False},
         "settings": {"paused": False, "conflicts": {"mode": "ask"}, "pdf": {"textSize": "medium"}, "ink": {"bringBack": True},
                      "notebooks": {"writeBack": True, "pageImages": True}, "display": {"remarkableNumbers": False},
                      "deletions": {"removal": "trash", "agreed": False, "copyDeleted": "keep"}},
         "folders": {"send": [], "import": []},
         "status": {"version": 1, "ok": True, "paused": False, "time": __import__("datetime").datetime.now().isoformat(timespec="seconds"), "counts": {"notes": 137, "notebooks": 22}, "trashDays": 30,
                    "trash": [], "notSynced": [], "conflicts": [], "log": []}}
actions = []
page.route("**/ui/api/obsidian", lambda route: route.fulfill(status=200, content_type="application/json", body=json.dumps(vault)))
page.route("**/ui/api/obsidian/action", lambda route: (actions.append(route.request.post_data_json), route.fulfill(status=200, content_type="application/json", body='{"message": "Done"}')))
page.route("**/ui/api/obsidian/import-files", lambda route: (actions.append(route.request.post_data_json), route.fulfill(status=200, content_type="application/json", body='{"ok": true}')))
# one page: the status, what needs you, what syncs, when things disagree, kept for you, advanced
vault["status"]["log"] = ["09:00:01 Sent: Garden plan.md", "09:00:02 Brought in: Meeting, 1 page"]
vault["status"]["waiting"] = {"id": "w1", "count": 12, "items": ["Notes/Note 01.md", "Notes/Note 02.md"]}
page.goto(base + "/connections/obsidian")
page.wait_for_selector(".ob-now", timeout=15000)
check(page.locator(".ob-now .k-status", has_text="Needs you").count() == 1 and page.locator(".k-lead").count() == 0, "the sync says Needs you while removals wait, and the page has no sentence under its name")
check([h.strip() for h in page.locator(".cn-h2").all_inner_texts()] == ["Needs you", "Folders", "Settings"], "the Obsidian page: the sync on top, then what needs you, the folders and the settings")
check(page.locator(".ob-folders").get_by_role("button", name="Choose folders").nth(1).is_visible() and page.get_by_role("switch", name="Vault under Import files").is_visible(),
      "the folders that sync are chosen on the page itself, not in a closed group")
heads = [t.split("\n") for t in page.locator(".k-foldg-head").all_inner_texts()]
check([h[0] for h in heads] == ["reMarkable", "Obsidian Vault", "File management", "Advanced"]
      and page.locator(".k-foldg-head[aria-expanded=true]").count() == 0 and heads[0][1:] == ["Medium"] and heads[2][1:] == ["Ask · Trash"],
      "the rest is one list of groups, closed, each with one state word: %s" % heads)
ob_open("ob-notes")
ob_open("ob-rules")
check(page.locator(".k-foldg-head[aria-expanded=true]").count() == 1 and page.get_by_role("switch", name="Bring handwriting back").is_hidden(), "one group is open at a time")
shot("obsidian-page")
check(icons_off() == [], "the Obsidian page's row icons, its brand tile with them, are on one column at one size: %s" % icons_off())
page.get_by_role("button", name="Look").click()
check([t.strip() for t in page.locator("dialog .k-row .t").all_inner_texts()] == ["Notes/Note 01.md", "Notes/Note 02.md", "and 10 more"], "the waiting removals are listed in a dialog")
page.locator("dialog").get_by_role("button", name="Close").click()
page.locator(".ob-needs").get_by_role("button", name="Allow").click()
check("12 removals" in page.inner_text("dialog") and page.evaluate("() => document.activeElement.textContent") == "Cancel", "allowing the removals asks first, Cancel in focus")
page.locator("dialog").get_by_role("button", name="Allow these removals").click()
page.wait_for_timeout(500)
check(actions and actions[-1] == {"type": "allow", "target": "w1"}, "allowing sends the removals' id: %s" % actions[-1:])
ob_open("ob-advanced").locator(".k-row", has_text="Recent activity").get_by_role("button", name="Show").click()
check([t.strip() for t in page.locator("dialog .k-row .t").all_inner_texts()] == ["09:00:02 Brought in: Meeting, 1 page", "09:00:01 Sent: Garden plan.md"], "Recent activity opens the log, newest first")
page.locator("dialog").get_by_role("button", name="Close").click()
vault["status"]["log"] = []
del vault["status"]["waiting"]
page.get_by_role("switch", name="Vault under Import files").click()
page.wait_for_timeout(300)
check(actions and actions[-1] == {"on": True}, "the vault under Import files is a switch on the Obsidian page")
check(page.get_by_role("heading", name="Sent notes").count() == 0 and page.get_by_role("searchbox", name="Find a note").count() == 0, "the web ui lists no sent notes: sending happens on the reMarkable and in Obsidian")
ob_open("ob-rules").locator("button[name='Changed in both places']").click()
check(page.locator("[role=listbox] [role=option]").count() == 4, "a note changed in both places: four ways, in the one select")
page.keyboard.press("Escape")
# removals are a choice of two, not a button: only switching to Delete for good asks, with a tick, and says first
# what happens to handwriting while it is not kept
check(page.get_by_role("button", name="Delete for good").count() == 0 and page.locator("button[name='When a note is removed']").inner_text().strip() == "To Trash", "how a note is removed is a choice, and it stands at To Trash")
page.locator("button[name='When a note is removed']").click()
check([o.strip() for o in page.locator("[role=listbox] [role=option]").all_inner_texts()] == ["To Trash", "Delete for good"], "the two ways a note is removed")
page.get_by_role("option", name="Delete for good").click()
said = page.inner_text("dialog")
go = page.locator("dialog").get_by_role("button", name="Delete for good")
check(said.index("handwriting") < said.index("no way back") and go.is_disabled(), "switching to Delete for good asks first: the handwriting comes first, and its button waits for the tick")
page.locator("dialog .k-require input").check()
check(go.is_enabled(), "the tick frees Delete for good")
page.locator("dialog").get_by_role("button", name="Cancel").click()
check(page.locator("button[name='When a note is removed']").inner_text().strip() == "To Trash", "cancelled, the choice stays at To Trash")
vault["status"]["trash"] = [{"id": "t1", "where": "vault", "from": "Notes/Old.md", "path": "reMarkable/Trash/Old.md", "at": 1}]
page.locator(".k-row", has_text="No longer synced").wait_for(timeout=15000)
empty = ob_open("ob-rules").get_by_role("button", name="Empty")
empty.wait_for(timeout=15000)
empty.click()
check(page.locator("dialog").get_by_role("button", name="Empty").is_disabled() and "restored" in page.inner_text("dialog"), "emptying the trash waits for the same tick as in the plugin")
page.locator("dialog").get_by_role("button", name="Cancel").click()
vault["status"]["trash"] = []
page.get_by_role("button", name="Empty").wait_for(state="detached", timeout=15000)
rules = ob_open("ob-rules")
check(not rules.get_by_role("switch", name="Keep handwriting").is_checked() and rules.locator(".k-row", has_text="Trash").count() >= 1 and rules.locator(".k-row", has_text="No longer synced").count() == 1,
      "File management holds what was under Kept, and handwriting is not kept unless switched on")
rules.get_by_role("switch", name="Keep handwriting").click()
page.wait_for_timeout(300)
check(actions and actions[-1] == {"type": "keepHandwriting", "target": "on"}, "Keep handwriting asks the server: %s" % actions[-1:])
shot("obsidian-settings")
page.set_viewport_size({"width": 375, "height": 800})
wide = page.evaluate("() => document.documentElement.scrollWidth")
squeezed = page.evaluate("() => [...document.querySelectorAll('.k-row .main')].filter((m) => m.offsetParent && m.getBoundingClientRect().width < 150).length")
check(wide <= 375 and squeezed == 0, "the Obsidian page fits a 375 px phone: %d, %d squeezed" % (wide, squeezed))
shot("obsidian-phone")
page.set_viewport_size({"width": 1280, "height": 800})
# the rmObsidian patches on a linked tablet, above Pause everything: their state, version and one button, Install,
# Update or Repair, as on the tablet's Tools
vault["switch"] = {"token": False, "lastAsked": None}
page.reload()
patches = page.locator(".ob-now .k-row", has_text="rmObsidian patches")
check("No linked tablet" in patches.inner_text() and patches.get_by_role("link", name="Devices").count() == 1 and page.get_by_role("button", name="Download the files").count() == 0,
      "with no linked tablet, the patches row says so and links Devices, and nothing is put on by hand")
check(page.locator(".ob-now .k-row").nth(1).inner_text().startswith("rmObsidian patches") and "Pause everything" in page.locator(".ob-now .k-row").nth(2).inner_text(),
      "the rmObsidian patches row is right above Pause everything")
linked = {"device": "RM03B0000000000", "linked": True, "unpaired": False, "current": True, "version": "3.29.1.0", "product": "reMarkable Paper Pro Move", "tripletap": "", "obsidian": "", "paprika": "", "pairing": None, "pairExpired": False,
          "pieces": {"obsidian": {"state": "current", "installed": "7e2981fb", "pinned": "7e2981fb"}}}
page.route("**/ui/api/tablets", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps({"links": [linked]})))
# its readiness, read by the actions that wait on it: free now, unless a step below says otherwise
tab_ready = {"reachable": True, "lastSeen": None, "battery": None, "restarts": {"count": 0, "windowMin": 10, "nextOkAt": None}, "busy": None,
             "goodTime": True, "reason": "Now is a good time: the tablet answers and nothing else runs on it."}
tab_now = dict(tab_ready)
page.route("**/ui/api/tablets/RM03B0000000000/readiness", lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps(tab_now)))
page.reload()
entries = page.locator(".ob-now .k-row", has_text="rmObsidian patches")
entries.get_by_role("button", name="Repair").wait_for(timeout=15000)
check("Installed" in entries.inner_text() and "Version 7e2981fb" in entries.inner_text() and entries.get_by_role("button").count() == 1 and entries.get_by_role("link").count() == 0,
      "installed: the state, its version and the one button Repair")
linked["configs"] = {"rmobsidian": {"state": "refused"}}
page.reload()
entries.get_by_role("button", name="Repair").wait_for(timeout=15000)
repaired = []
page.route("**/actions/repair-config*", lambda r: (repaired.append(r.request.url), r.fulfill(status=200, content_type="application/json", body="{}")))
entries.get_by_role("button", name="Repair").click()
check("restarts the reMarkable UI" in page.inner_text("dialog"), "Repair asks first and says the reMarkable UI restarts")
page.locator("dialog").get_by_role("button", name="Repair").click()
page.wait_for_timeout(500)
check(len(repaired) == 1 and repaired[0].endswith("client=rmobsidian"), "Repair writes the menu entries' config.qml again: %s" % repaired)
page.unroute("**/actions/repair-config*")
# asleep, Repair waits: its dialog offers Run when it is back and queues repair-config with its client
queued = []
tab_now.update({"reachable": False, "goodTime": False, "reason": "Not now: the tablet is asleep or off the network. Wake it, then try again."})
page.route("**/ui/api/tablets/RM03B0000000000/queue**", lambda r: (queued.append(r.request.post_data), r.fulfill(status=200, content_type="application/json", body='{"id": 3, "runAt": null}')))
page.reload()
entries.get_by_role("button", name="Repair").wait_for(timeout=15000)
page.wait_for_timeout(500)
entries.get_by_role("button", name="Repair").click()
page.locator("dialog[open]").get_by_role("button", name="Run when it is back").wait_for(timeout=10000)
page.locator("dialog[open]").get_by_role("button", name="Run when it is back").click()
page.wait_for_timeout(500)
check(queued[:1] and json.loads(queued[0]) == {"action": "repair-config", "args": {"client": "rmobsidian", "confirmed": "repair-config"}, "when": "back"},
      "asleep, Repair is queued on the server with its client: %s" % queued)
tab_now.update(tab_ready)
page.unroute("**/ui/api/tablets/RM03B0000000000/queue**")
linked.pop("configs")
# not on the tablet yet: Install asks first, says the interface restarts, and runs install-obsidian on that tablet
linked["pieces"] = {"obsidian": {"state": "none", "installed": "", "pinned": "7e2981fb"}}
installs = []
page.route("**/actions/install-obsidian*", lambda r: (installs.append((r.request.method, r.request.url)), r.fulfill(status=200, content_type="application/json", body="{}")))
page.reload()
entries.get_by_role("button", name="Install").wait_for(timeout=15000)
entries.get_by_role("button", name="Install").click()
check("restarts the reMarkable UI" in page.inner_text("dialog[open]"), "Install asks first and says the reMarkable UI restarts")
page.locator("dialog[open]").get_by_role("button", name="Install").click()
page.wait_for_timeout(500)
check(len(installs) == 1 and installs[0][0] == "POST" and "/RM03B0000000000/actions/install-obsidian" in installs[0][1],
      "Install puts the menu entries on that tablet: %s" % installs)
page.unroute("**/actions/install-obsidian*")
# installed and working, Repair puts it on again, the files replaced
installs = []
linked["pieces"] = {"obsidian": {"state": "current", "installed": "7e2981fb", "pinned": "7e2981fb"}}
page.route("**/actions/install-obsidian*", lambda r: (installs.append(r.request.url), r.fulfill(status=200, content_type="application/json", body="{}")))
page.reload()
entries.get_by_role("button", name="Repair").wait_for(timeout=15000)
entries.get_by_role("button", name="Repair").click()
check("restarts the reMarkable UI" in page.inner_text("dialog[open]") and "again" in page.inner_text("dialog[open]"), "Repair of a working install asks first and says it puts it on again")
page.locator("dialog[open]").get_by_role("button", name="Repair").click()
page.wait_for_timeout(500)
check(len(installs) == 1 and "install-obsidian?replace=true" in installs[0], "Repair of a working install runs install-obsidian with its files replaced: %s" % installs)
page.unroute("**/actions/install-obsidian*")
# an update waiting: Update
linked["pieces"] = {"obsidian": {"state": "update", "installed": "7e2981fb", "pinned": "0123abcd"}}
page.reload()
entries.get_by_role("button", name="Update").wait_for(timeout=15000)
check(entries.get_by_role("button").count() == 1, "an update waiting: the one button is Update")
linked["pieces"] = {"obsidian": {"state": "none", "installed": "", "pinned": "7e2981fb"}}
# on software the install was not tested on, it is left to the tablet's Tools
linked["tested"] = False
page.reload()
entries.get_by_role("link", name="Open Tools").wait_for(timeout=15000)
check(entries.get_by_role("button", name="Install").count() == 0, "on untested software Install is left to the tablet's Tools")
linked.pop("tested")
linked["pieces"] = {"obsidian": {"state": "update", "installed": "7e2981fb", "pinned": "0123abcd"}}
page.goto(base + "/connections")
conn("Obsidian").locator(".k-tag", has_text="Update").wait_for(timeout=15000)
check(icons_off() == [], "the Connections list's icons, brand tiles and plain ones, are on one column at one size: %s" % icons_off())
check(True, "the Obsidian row in Connections says an update waits")
page.unroute("**/ui/api/tablets")
page.unroute("**/ui/api/tablets/RM03B0000000000/readiness")
page.unroute("**/ui/api/obsidian/import-files")
page.unroute("**/ui/api/obsidian/action")
page.unroute("**/ui/api/obsidian")
page.goto(base + "/connections")

# Paprika: connected with the account's login (run.sh points the server at fake_paprika.py), then its page
# gives the app on the reMarkable its settings file
add("Paprika")
check(page.locator("input[name=name]").count() == 0 and page.locator("input[name=paprikapassword][type=password]").count() == 1, "Paprika is connected with the account's email and password")
page.locator("input[name=paprikaemail]").fill("cook@example.com")
page.locator("input[name=paprikapassword]").fill("not-the-password")
page.get_by_role("button", name="Connect", exact=True).click()
try:
    page.wait_for_selector(".k-result.failed:has-text('Paprika refused')", timeout=15000)
    check(True, "a login Paprika refuses says so and is not kept")
except Exception:
    check(False, "a login Paprika refuses says so: " + " | ".join(page.locator(".k-result").all_inner_texts()))
page.locator("input[name=paprikapassword]").fill("CHANGE_ME_e2e_only")
page.get_by_role("button", name="Try again").click()
page.wait_for_url("**/connections/paprika", timeout=30000)
page.wait_for_selector(".pk-status .k-dot.ok", timeout=30000)
read = page.locator(".pk-status .k-row").first.inner_text()
check("2 in the pantry" in read and "1 to buy on Groceries" in read, "the Paprika page says what it read in one line: " + read.replace("\n", ", "))
shot("paprika")
check(icons_off() == [], "the Paprika page's row icons, its brand tile with them, are on one column at one size: %s" % icons_off())
check([h.strip() for h in page.locator(".cn-h2").all_inner_texts()] == ["Settings"] and page.locator(".pk-status .k-row").first.get_by_role("button", name="Sync now").count() == 1
      and "Connected" in page.locator(".pk-status .k-row").first.inner_text(),
      "built as the Obsidian page: the status with Connected and Sync now, then Settings")
check(page.locator(".k-pagehead p").count() == 0, "the page has no lead sentence")
app_row = page.locator(".pk-status .k-row", has_text="rmPaprika app")
check("No linked tablet" in app_row.inner_text() and app_row.get_by_role("link", name="Devices").count() == 1, "with no linked tablet, the rmPaprika app row says so and links Devices")
check(page.get_by_role("switch").count() == 1 and page.get_by_role("switch", name="Pause everything").count() == 1 and page.locator("input[name=paprikafolder]").count() == 0 and not re.search(r"\bpen\b|handwrit", page.locator(".page").inner_text()), "the page offers neither a document in the library nor anything about handwriting")
# a failed sync: one plain sentence, the server's own words folded under Details
def failing(route):
    r = route.fetch()
    body = r.json()
    body.setdefault("status", {})["error"] = "HTTP 502 from the Paprika api"
    route.fulfill(response=r, body=json.dumps(body))
page.route(re.compile(r"/ui/api/paprika$"), failing)
page.reload()
sync_failed = page.locator(".k-notice", has_text="The last sync failed")
sync_failed.wait_for(timeout=15000)
check("Sync now tries again" in sync_failed.inner_text() and sync_failed.locator("details pre").is_hidden() and "HTTP 502" in sync_failed.locator("details pre").text_content(),
      "a failed sync says what to do in one sentence and folds the server's words under Details")
page.unroute(re.compile(r"/ui/api/paprika$"))
page.reload()
page.wait_for_selector(".pk-status .k-dot.ok", timeout=30000)
page.locator("#pk-account .k-foldg-head").click()
by_hand = page.locator(".k-row", has_text="Without a linked tablet")
by_hand.wait_for(timeout=15000)
steps = by_hand.get_by_role("link", name="Steps").get_attribute("href")
check(steps.endswith("/docs/usage/paprika.md#without-a-linked-tablet") and page.locator("pre[aria-label=Commands]").count() == 0 and "scp " not in page.inner_text("body"),
      "the way by hand is in the documentation, one link from the page, and no lines to paste are on it")
with page.expect_download() as saved:
    by_hand.get_by_role("button", name="Download config.qml").click()
qml = open(saved.value.path(), encoding="utf-8").read()
page.wait_for_selector("pre[aria-label=Key]", timeout=15000)
token = page.locator("pre[aria-label=Key]").inner_text().strip()
check(len(token) == 40 and ('property string token: "%s"' % token) in qml and ('property string url: "%s/paprika"' % base) in qml, "config.qml for the app is downloaded, with this server's address and a key shown once")
check(page.get_by_role("button", name="New key").count() == 0 and "Make a new key" not in page.inner_text("body"),
      "once a key is made, the page offers no row to make a new one: disconnecting and connecting again does")
state = page.request.get(base + "/paprika/api/state", headers={"Authorization": "Bearer " + token})
check(state.ok and [s["key"] for s in state.json()["sections"]] == ["pantry", "L1"], "the app's token opens the app's api")
check(page.request.get(base + "/paprika/api/state", headers={"Authorization": "Bearer " + "x" * 40}).status == 401, "another token does not")
added = page.request.post(base + "/paprika/api/add", headers={"Authorization": "Bearer " + token}, data={"list": "pantry", "name": "Olives"})
check(added.ok and "Olives" in [i["text"] for g in added.json()["state"]["sections"][0]["groups"] for i in g["items"]], "an item typed in the app goes into the pantry")
# how often: the one select each, in its fold
page.locator("#pk-often .k-foldg-head").click()
page.locator("button[name='While the app is closed']").click()
page.locator("[role=listbox] [role=option]", has_text="Never").click()
page.wait_for_selector("text=Saved", timeout=15000)
page.reload()
page.locator("#pk-often .k-foldg-head").click()
page.wait_for_selector("button[name='While the app is closed']", timeout=30000)
check("Never" in page.inner_text("button[name='While the app is closed']"), "the pace is kept")
# Pause everything, as on the Obsidian page: the word is Paused and the recent activity says so (Sync now's refusal
# while paused is in the server's tests)
page.get_by_role("switch", name="Pause everything").click()
page.wait_for_selector(".pk-status .k-row:has-text('Paused')", timeout=15000)
check(True, "paused, the page says Paused")
page.reload()
page.wait_for_selector(".pk-status .k-row:has-text('Paused')", timeout=30000)
check(page.get_by_role("switch", name="Pause everything").is_checked(), "the pause is kept")
page.get_by_role("switch", name="Pause everything").click()
page.wait_for_selector(".pk-status .k-row:has-text('Connected')", timeout=15000)
page.locator("#pk-advanced .k-foldg-head").click()
page.locator(".k-row", has_text="Recent activity").get_by_role("button", name="Show").click()
activity = page.locator("dialog[open]").inner_text()
check("Recent activity" in activity and "Read Paprika" in activity and "No longer paused" in activity and "cook@example.com" not in activity,
      "Recent activity lists the last runs, each with its time and a sentence, and nothing of the account")
page.locator("dialog[open]").get_by_role("button", name="Close").click()
page.locator("#pk-advanced .k-foldg-head").click()
# disconnecting is under Advanced, last; it asks first, and says the app on the tablet stops until it gets a new key
page.locator("#pk-advanced .k-foldg-head").click()
check(page.locator("#pk-advanced .k-row .t").get_by_text("Heartbeat", exact=True).count() == 1, "the heartbeat is under Advanced, named as on the Obsidian page")
page.get_by_role("button", name="Disconnect", exact=True).click()
check("Install or Repair gives it a new key" in page.inner_text("dialog"), "disconnecting asks first and says the app stops until Install or Repair gives it a new key")
page.locator("dialog").get_by_role("button", name="Cancel").click()
page.set_viewport_size({"width": 375, "height": 800})
wide = page.evaluate("() => document.documentElement.scrollWidth")
check(wide <= 375, "the Paprika page fits a 375 px phone: %d" % wide)
# every fold open in turn: a row in a closed fold has no width
squeezed = 0
for fid in ("pk-often", "pk-account", "pk-advanced"):
    if page.locator("#%s .k-foldg-head" % fid).get_attribute("aria-expanded") != "true":
        page.locator("#%s .k-foldg-head" % fid).click()
    squeezed += page.evaluate("() => [...document.querySelectorAll('.k-row .main')].filter((m) => m.offsetParent && m.getBoundingClientRect().width < 150).length")
check(squeezed == 0, "on a phone no Paprika row squeezes its text: %d" % squeezed)
padded = page.evaluate("() => [...document.querySelectorAll('.k-row .main')].filter((m) => m.getBoundingClientRect().height > [...m.children].reduce((a, c) => a + c.getBoundingClientRect().height, 0) + 16).length")
check(padded == 0, "on a phone no row has blank space under its text: %d" % padded)
shot("paprika-phone")
page.set_viewport_size({"width": 1280, "height": 800})
shot("paprika-app")
page.goto(base + "/connections")
page.wait_for_selector(".cn-list [data-kind=paprika]", timeout=15000)
pk = page.locator(".cn-list [data-kind=paprika]")
check("cook@example.com" in pk.inner_text() and pk.locator(".k-dot.ok").count() == 1 and "Connected" in pk.inner_text() and "running" not in pk.inner_text().lower(),
      "Connections lists Paprika with its account and how it is doing, a dot and a word: " + pk.inner_text())
check(pk.count() == 1 and page.locator(".k-pagehead p").count() == 0 and page.locator(".cn-list").get_by_text("On", exact=True).count() == 0,
      "Connections has a name only, lists Paprika once and says Connected, never On")
# a stored record of a kind this server no longer makes is listed, not hidden: its own row opens its page with Remove
def with_leftover(route):
    resp = route.fetch()
    items = resp.json() + [{"ID": "leftover-1", "Name": "Old Paprika", "Provider": "paprika"}]
    route.fulfill(response=resp, body=json.dumps(items))
page.route("**/ui/api/integrations", with_leftover)
page.reload()
left = page.locator(".cn-list a[href='/connections/item/leftover-1']")
left.wait_for(timeout=15000)
check(left.count() == 1 and "Old Paprika" in left.inner_text() and page.locator(".cn-list [data-kind=paprika]").count() == 2,
      "a leftover record of an old kind is listed as its own row, beside the Paprika connection")
page.unroute("**/ui/api/integrations", with_leftover)
pk.click()
page.wait_for_url("**/connections/paprika", timeout=15000)
page.locator("#pk-advanced .k-foldg-head").click()
page.get_by_role("button", name="Disconnect").click()
# a change still on its way to Paprika is lost: the dialog then asks for a tick
if page.locator("dialog .k-require input").count():
    page.locator("dialog .k-require input").check()
page.locator("dialog").get_by_role("button", name="Disconnect").click()
page.wait_for_url("**/connections", timeout=15000)
page.wait_for_selector("text=No connections yet", timeout=15000)
check(page.request.get(base + "/paprika/api/state", headers={"Authorization": "Bearer " + token}).status == 401, "disconnecting ends the app's token")

# mods: added from Connections in two steps, mods turned on here, then Vellum on a linked tablet; with no linked tablet
# the second step asks for a link first. They live on the tablet's Mods tab (its steps are in tablet.py)
add("Mods")
page.get_by_role("button", name="Turn on mods").click()
page.wait_for_selector("text=Mods are on", timeout=15000)
check(page.get_by_text("Link a tablet first, on its Overview.").count() == 1 and page.get_by_role("button", name="Install Vellum").count() == 0,
      "mods are turned on from Connections, and with no linked tablet Install Vellum waits for a link")
# a tablet with Vellum opens its Mods; one without Vellum is offered Install Vellum, also where xovi runs on its own
three = {"links": [{"device": d, "linked": True, "system": sysd} for d, sysd in
                   [("t-vel", {"vellum": "yes", "xovi": "yes"}), ("t-xovi", {"vellum": "no", "xovi": "yes"}), ("t-none", {"vellum": "no", "xovi": "no"})]]}
page.route(re.compile(r"/ui/api/tablets$"), lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps(three)))
page.route(re.compile(r"/ui/api/tablets/t-[a-z]+/check"), lambda r: r.fulfill(status=200, content_type="application/json", body="{}"))
page.route(re.compile(r"/ui/api/devices$"), lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps(
    [{"id": "t-vel", "named": True, "description": "Vellum tablet"}, {"id": "t-xovi", "named": True, "description": "Xovi tablet"}, {"id": "t-none", "named": True, "description": "Bare tablet"}])))
page.reload()
page.wait_for_selector("text=Its mods run without Vellum", timeout=15000)
srow = lambda n: page.locator(".k-row", has_text=n)
check(srow("Vellum tablet").get_by_role("link", name="Open Mods").count() == 1 and srow("Vellum tablet").get_by_role("button", name="Install Vellum").count() == 0
      and srow("Xovi tablet").get_by_role("button", name="Install Vellum").count() == 1 and srow("Bare tablet").get_by_role("button", name="Install Vellum").count() == 1
      and "No Vellum yet" in srow("Bare tablet").inner_text(),
      "Install Vellum is offered wherever Vellum is not, also beside mods that run without it")
srow("Xovi tablet").get_by_role("button", name="Install Vellum").click()
asked = page.locator("dialog[open]").inner_text()
check("No restart. The tablet's app keeps running." in asked and "installs no mods" in asked, "Install Vellum asks first and restarts nothing: %s" % asked)
page.locator("dialog[open]").get_by_role("button", name="Cancel").click()
page.unroute(re.compile(r"/ui/api/tablets$"))
page.unroute(re.compile(r"/ui/api/devices$"))
page.unroute(re.compile(r"/ui/api/tablets/t-[a-z]+/check"))
# what the server kept may be older than the tablet: the page reads each tablet as it opens, and again after an install
late = lambda vellum: json.dumps({"links": [{"device": "t-late", "linked": True, "system": {"vellum": vellum, "xovi": "yes"}}]})
read, installed = [], []
page.route(re.compile(r"/ui/api/tablets$"), lambda r: r.fulfill(status=200, content_type="application/json", body=late("yes" if read else "no")))
page.route(re.compile(r"/ui/api/devices$"), lambda r: r.fulfill(status=200, content_type="application/json", body=json.dumps([{"id": "t-late", "named": True, "description": "Late tablet"}])))
page.route(re.compile(r"/ui/api/tablets/t-late/check"), lambda r: (read.append(r.request.url), r.fulfill(status=200, content_type="application/json", body="{}")))
page.reload()
page.wait_for_selector("text=Vellum is on it", timeout=15000)
check(any("quiet=true" in u for u in read) and srow("Late tablet").get_by_role("button", name="Install Vellum").count() == 0,
      "a tablet whose Vellum came after the server's last check is read as the page opens and is not offered Vellum again")
page.unroute(re.compile(r"/ui/api/tablets$"))
page.unroute(re.compile(r"/ui/api/tablets/t-late/check"))
page.route(re.compile(r"/ui/api/tablets$"), lambda r: r.fulfill(status=200, content_type="application/json", body=late("yes" if installed else "no")))
page.route(re.compile(r"/ui/api/tablets/t-late/check"), lambda r: r.fulfill(status=200, content_type="application/json", body="{}"))
page.route("**/actions/vellum-install*", lambda r: (installed.append(r.request.url), r.fulfill(status=200, content_type="application/json", body='{"code": 0}')))
page.reload()
page.wait_for_selector("text=Its mods run without Vellum", timeout=15000)
srow("Late tablet").get_by_role("button", name="Install Vellum").click()
page.locator("dialog[open]").get_by_role("button", name="Install Vellum").click()
page.wait_for_selector("text=Vellum is on it", timeout=15000)
check(len(installed) == 1 and srow("Late tablet").get_by_role("button", name="Install Vellum").count() == 0,
      "after Install Vellum the row says Vellum is on it, with no second offer")
page.keyboard.press("Escape")
for u in (r"/ui/api/tablets$", r"/ui/api/devices$", r"/ui/api/tablets/t-late/check"):
    page.unroute(re.compile(u))
page.unroute("**/actions/vellum-install*")
page.goto(base + "/mods")
page.wait_for_url("**/tablet/*/mods", timeout=15000)
page.wait_for_selector("text=Not linked yet", timeout=15000)
check(True, "the tablet's Mods tab asks for a link first")
# Remove the connection, under the tab's Settings: asked first, and by default the tablets keep Vellum and the mods
page.locator(".k-empty").get_by_role("link", name="Settings").click()
page.wait_for_url("**/mods/settings", timeout=15000)
page.get_by_role("button", name="Remove", exact=True).click()
check("Nothing changes on the tablet" in page.locator("dialog").inner_text() and page.locator("dialog").get_by_label("Keep Vellum and the mods on the tablet").is_checked(),
      "removing the Mods connection keeps Vellum and the mods on the tablet unless asked otherwise")
page.locator("dialog").get_by_role("button", name="Remove the connection", exact=True).click()
page.wait_for_selector("text=Mods are off on this server", timeout=15000)
page.goto(base + "/connections")
page.wait_for_selector("text=No connections yet", timeout=15000)
check(True, "mods are removed again")
