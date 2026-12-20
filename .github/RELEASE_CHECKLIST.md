# Release checklist

Open as an issue with `gh issue create --title "Release x.y.z checklist" --body-file .github/RELEASE_CHECKLIST.md`.

## Before the version

- [ ] `scripts/changelog.sh gather` has moved the files of `changelog.d/` under `## Unreleased`, before the section
      is renamed to the version (until after 1.2.0)
- [ ] `CHANGELOG.md` has the release's entries under `## Unreleased`
- [ ] `scripts/check.sh --e2e /path/to/rmapi` passes; CI and Lint are green on `main`
- [ ] `tests/parity/run.sh` against the Go server shows no unexpected difference

## On a device

Use a copy of the data folder and the same `JWT_SECRET_KEY` and `STORAGE_URL` as the running server, with the image
built from this commit.

- [ ] The reMarkable, still paired, shows the cloud as connected
- [ ] A notebook made on the reMarkable appears in the web ui within seconds, and opens with its template, typed text,
      layers and a line of each pen
- [ ] A PDF uploaded in the web ui appears on the reMarkable; ink written on it shows in the web ui on its page
- [ ] Rename, move and Move to trash in the web ui reach the reMarkable; Put back returns the document
- [ ] Archive takes a document off the reMarkable; Restore brings it back in its folder
- [ ] A document deleted on the reMarkable leaves the web ui
- [ ] Unpair the reMarkable, pair it again with a new code
- [ ] With a second account that has a paired reMarkable: Share a copy reaches it
- [ ] Whatever is configured: an integration, email, screen share, handwriting conversion
- [ ] The linked tablet's page reads **Linked**, and each install row says what the tablet has
- [ ] The reMarkable's Home cloud page shows the server online with this version
- [ ] Obsidian: a note changed in the vault reaches the reMarkable, a notebook comes back as a note, and **Send to
      vault** lands in `Inbox/reMarkable/`
- [ ] Paprika: a tick in the rmPaprika app reaches Paprika and one made in Paprika comes back; a recipe opens
- [ ] The server log has no `level=error` line

## Publishing

- [ ] `version` in `Cargo.toml` is x.y.z, `Cargo.lock` follows, the CHANGELOG section is dated
- [ ] Approval given for the tag
- [ ] The tag `vx.y.z` is pushed; Build and release is green; `ghcr.io/maymipr/rmfakecloud-rs:vx.y.z` pulls on amd64 and
      arm64
