# Convert on the reMarkable

[rmConverter](https://github.com/MaymiPR/rmConverter) (`rm-convert`) is a small program that runs on the reMarkable itself. It makes a notebook of a PDF and a PDF of a
notebook from the reMarkable's own files: no server is asked and no Wi-Fi is needed. It is an add-on of its own;
a reMarkable without it converts through the server, as [the Obsidian page](obsidian.md) describes.

For reMarkable software 3.29.1.0, with [xovi](https://github.com/asivery/xovi) and its qt-resource-rebuilder
extension.

## What it does

Hold a document in the file list, tap **More**, then **Convert to notebook** (on a PDF) or **Convert to PDF** (on a
notebook). With several documents selected the entry shows when all are of one kind, and converts them one after the
other in one go; reading a selection of several needs the server's Home cloud patch.

- **Convert to notebook** makes a notebook with one page for each PDF page, holding that page's text as typed
  text. A page without text, as a scan has, is blank. The handwriting of each PDF page is on its notebook page, in a
  layer named after the PDF page.
- **Convert to PDF** draws the notebook's pages as a PDF. The handwriting stays handwriting: it lies on the PDF's
  pages as strokes, which the reMarkable can still erase and move.
- **Back again:** the form that is replaced is kept whole on the reMarkable. Converting back brings that same
  document back, with what was written on the other form since, so a PDF that became a notebook and a PDF again is
  the original PDF with the new handwriting on its pages.

The new document appears in the same folder under the same name, and the replaced one goes to the reMarkable's
trash. The reMarkable's normal sync carries both changes to the cloud afterwards.

## With an Obsidian vault

Some documents are the server's to convert: a note sent from the vault, whose convert changes the note itself, and a
document the server converted before and keeps the other form of. With rmObsidian's menu patch set up, the
**Convert** entry asks the server which documents those are (`GET /obsidian/api/converts`), sends them to the
server as before, and gives the others to the program. The program keeps the list it was told last, so with no
Wi-Fi the last list counts; a note sent since then is the one case to convert with Wi-Fi on. A server from before
this question converts every document itself.

## What it needs

- **USB web interface** switched on (Settings, Storage). The program hands the new document to the reMarkable's
  interface through it, on the reMarkable itself; no cable is needed.
- The document on the reMarkable: one that is archived to the cloud is brought back first.

Ebooks and folders are not converted. A PDF locked with a password is refused, and nothing is changed.

## The files

| File | Where on the reMarkable | What it is |
|---|---|---|
| `rm-convert` | `/home/root/rm-convert/rm-convert` | the program, one static file for the reMarkable's processor |
| `rm-convert.sh` | `/home/root/xovi/scripts/post-start/rm-convert.sh` | xovi's start hook: runs the program whenever the patched interface runs |
| `rm-convert-3.29.qmd` | `/home/root/xovi/exthome/qt-resource-rebuilder/` | the **Convert** entry in the menu |

The program listens on `127.0.0.1:7391` only. The hook starts it as a transient systemd unit, `rm-convert`, so
nothing is written to the system partition; after a boot it runs again once xovi is started. Its own folder holds
`state.json` (which document is which form) and `kept/` (the replaced forms). An owner who has their own copies of
the reMarkable's fonts can put them in `/home/root/rm-convert/fonts`; typed text in a PDF is then set in them.

The three files come from the [rmConverter](https://github.com/MaymiPR/rmConverter) release this server pins, which
also holds the program's source; the tablet's page downloads them and checks each against its pinned sha256. A
tablet with the converter an older server installed keeps it as it is until a release is pinned, and then shows an
update. To remove the add-on, delete the three
files, run `systemctl stop rm-convert` and restart xovi. `kept/` holds the documents that were replaced; delete it
only when none of them is wanted back.

## When something does not work

| What shows | Why | What to do |
|---|---|---|
| **rmConverter is not running** | the program does not answer and no server convert is set up | restart reMarkable UI from the tablet's **Tools**, which runs the start hook |
| **Not converted: ... switch it on in Settings, Storage** | the USB web interface is off | switch it on and convert again |
| **Not converted: the document is in the cloud only** | the document is archived to the cloud | bring it back to the reMarkable first |
| **Converted; the replaced documents stay in My files** | the selection changed while the convert ran, so nothing was moved to the trash | move the replaced documents to the trash by hand |

`journalctl -u rm-convert` on the reMarkable shows one line for each document, and how long a convert took.
With rmObsidian's menu patch installed too, a convert goes to the server when the program does not answer.
