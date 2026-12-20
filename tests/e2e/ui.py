#!/usr/bin/env python3
"""Drives the real web ui in headless Chrome against a running server.

    ui.py http://localhost:3931 [screenshot-dir]

Expects the admin account test / testpass (first login on an empty data directory creates it)
and a document named "paper" uploaded beforehand (see run.sh). Needs `pip install playwright`
and a Chrome/Chromium on the machine.
"""
import base64
import hashlib
import json
import os
import re
import sys
import time
import urllib.parse
from playwright.sync_api import sync_playwright

base = sys.argv[1].rstrip("/")
# the web ui's own header, for requests the test sends beside the page (the server takes a change signed in by the
# cookie only with it or with JSON)
OWN_PAGE = {"X-RM-Request": "test"}
shots = sys.argv[2] if len(sys.argv) > 2 else None
problems = []


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what)
    if not cond:
        problems.append(what)


# The steps live in ui/, one file an area, run in this order in this one namespace, so a later area uses what an earlier
# one set up (the signed-in page, the paired device).
AREAS = ["signin", "documents", "tablet", "connections", "settings", "shell"]
HERE = os.path.dirname(os.path.abspath(__file__))


def run(area):
    path = os.path.join(HERE, "ui", area + ".py")
    with open(path, encoding="utf-8") as f:
        exec(compile(f.read(), path, "exec"), globals())


# The areas share one namespace, so a later area can use what an earlier one made. A name the runner or the fixture
# made is not theirs to take: a top-level `row = ...` in one area once replaced the fixture's row() helper, and an
# area further on failed for it. After each area, every such name must still be the same object. The guard's own
# names start with _e2e_, which no area uses.
def _e2e_names():
    return {k: v for k, v in globals().items() if not k.startswith("__") and k not in ("area", "_e2e_fixed")}


def _e2e_guard(area, fixed):
    taken = sorted(k for k, v in fixed.items() if globals().get(k, fixed) is not v)
    if taken:
        print("FAIL the %s area took a name the runner or the fixture made: %s; give it a name of its own" % (area, ", ".join(taken)))
        sys.exit(1)


with sync_playwright() as p:
    run("fixture")
    _e2e_fixed = _e2e_names()
    for area in AREAS:
        run(area)
        _e2e_guard(area, _e2e_fixed)

    # refused on purpose above: a local folder from the web ui, a wrong Obsidian setup URI, a wrong Paprika password,
    # a tablet link to a public address and to an address where nothing answers, the stand-in answer to the confirmed
    # password (a 400, so nothing links), an action on a tablet that is not
    # linked and an action the link does not have, Sync now on a tablet that is asleep, the updates switch on a
    # tablet that does not answer, an upload over a document of that name (409), the replace whose copy is made to
    # fail (500), the Unpair made to fail (500), a health check on a tablet busy with another action (409) and a
    # document's first-page picture made to fail (404)
    linked = "/ui/api/tablets/"
    upload = base + "/ui/api/documents/upload"
    unexpected = [b for b in bad if b not in ("409 " + upload, "500 " + upload) and "/ui/api/screenshare" not in b and "/ui/api/login" not in b and "403 " + base + "/ui/api/integrations" not in b and "400 " + base + "/ui/api/obsidian/connect" not in b and "400 " + base + "/ui/api/paprika/connect" not in b
                  and not (b.startswith(("400 ", "502 ")) and linked in b and b.endswith(("/probe", "/relink", "/tailscale", "/link")))
                  and not (b.startswith("404 ") and linked in b and "/actions/" in b)
                  and not (b.startswith("409 ") and "/ui/api/devices/" in b and b.endswith("/sync"))
                  and not (b.startswith("409 ") and linked in b and b.endswith("/health"))
                  and not (b.startswith("409 ") and linked in b and b.endswith("/forget"))
                  # Backups' list of what put backs replaced, refused once as busy on purpose, then asked again
                  and not (b.startswith("409 ") and linked in b and b.endswith("/replaced"))
                  and not (b.startswith("404 ") and b.split("?")[0].endswith(("/thumbnail", "/file")))
                  and not (b.startswith("500 ") and "/ui/api/devices/" in b and b.count("/") == base.count("/") + 4)
                  and not (b.startswith("502 ") and linked in b and "/actions/updates-" in b)]
    check(not unexpected, "no failed requests: %s" % unexpected[:5])
    errors = [e for e in errors if "status of 403" not in e and "status of 401" not in e and "status of 400" not in e and "status of 502" not in e and "status of 404" not in e
              and "status of 409" not in e and "status of 500" not in e]
    check(not errors, "no script errors: %s" % errors[:5])
    browser.close()

sys.exit(1 if problems else 0)
