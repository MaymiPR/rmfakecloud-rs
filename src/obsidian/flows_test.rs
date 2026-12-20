//! The integration's flows end to end: a server's storage with a notebook, and the vault in a new database. The
//! database is in the CouchDB named in RM_TEST_COUCHDB when there is one (CI's "Integrations against real servers"),
//! and otherwise in the stand-in of `fakecouch`, so the flows run in every test run.

use super::engine::Engine;
use super::livesync::Settings as Link;
use super::rmtext;
use super::state::*;
use crate::storage::testutil::storage;
use std::sync::Arc;

const OLD: i64 = 1_700_000_000_000;

async fn new_db(url: &str, user: &str, pass: &str) -> String {
    let name = format!("flows-{}", uuid::Uuid::new_v4().simple());
    let http = reqwest::Client::new();
    http.put(format!("{url}/{name}")).basic_auth(user, Some(pass)).send().await.unwrap().error_for_status().unwrap();
    // as LiveSync marks a database it sets up
    http.put(format!("{url}/{name}/obsydian_livesync_version")).basic_auth(user, Some(pass)).json(&serde_json::json!({"version": 12, "type": "versioninfo"})).send().await.unwrap().error_for_status().unwrap();
    name
}

fn notebook_zip(id: &str, name: &str, parent: &str, page: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let pid = "11111111-0000-0000-0000-000000000001";
    let content = serde_json::json!({"fileType": "notebook", "formatVersion": 2, "cPages": {"pages": [
        {"id": pid, "idx": {"timestamp": "1:2", "value": "ba"}, "template": {"timestamp": "1:2", "value": "P Lines medium"}}],
        "uuids": [{"first": "aaaaaaaa-0000-0000-0000-000000000000", "second": 1}]}});
    let meta = serde_json::json!({"visibleName": name, "type": "DocumentType", "parent": parent, "lastModified": "1"});
    let mut out = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut out);
    let o = zip::write::SimpleFileOptions::default();
    z.start_file(format!("{id}.content"), o).unwrap();
    z.write_all(content.to_string().as_bytes()).unwrap();
    z.start_file(format!("{id}.metadata"), o).unwrap();
    z.write_all(meta.to_string().as_bytes()).unwrap();
    z.start_file(format!("{id}/{pid}.rm"), o).unwrap();
    z.write_all(page).unwrap();
    z.finish().unwrap();
    out.into_inner()
}

#[tokio::test]
async fn the_flows_against_couchdb() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };

    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "alice";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let work = st.create_blob_folder(uid, "Work", "").unwrap();
    let nb_id = "22222222-0000-0000-0000-000000000002";
    let tablet = uuid::Uuid::parse_str("aaaaaaaa-0000-0000-0000-000000000000").unwrap();
    let page = rmtext::page_with_text("# Plan\n- [ ] milk\nHello **there**", &tablet).unwrap();
    st.create_from_rmdoc(uid, &work.id, &notebook_zip(nb_id, "Week", &work.id, &page), None).unwrap();
    let hub = crate::hub::Hub::new();
    let mut e = Engine::open(st.clone(), hub, None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();

    // the settings, as the plugin or the web ui writes them; a note to send, old enough to go
    let settings = serde_json::json!({"import": {"Work": true}, "send": {"Notes": true}});
    e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD).await.unwrap();
    e.vault.write("Notes/Trip.md", b"# Trip\nPack **bags**\n\n| a | b |\n|---|---|\n| 1 | 2 |\n", OLD).await.unwrap();
    e.run_once().await.unwrap();

    // flow 1: the notebook is in the vault
    let cover = "reMarkable/Work/Week/Week.md";
    let page_note = "reMarkable/Work/Week/Week Pages/Page 01.md";
    assert!(e.exists(cover), "{:?}", e.index.keys().collect::<Vec<_>>());
    let body = e.read_text(page_note).await.unwrap();
    assert!(body.contains("# Plan\n- [ ] milk\nHello **there**") && body.contains("Week Images/Page 01-"), "{body}");
    assert!(e.index.keys().any(|p| p.starts_with("reMarkable/Work/Week/Week Images/Page 01-") && p.ends_with(".svg")));
    assert!(e.read_text(cover).await.unwrap().contains("## Pages\n\n### [[reMarkable/Work/Week/Week Pages/Page 01|Page 1]]"));
    // the status file for the plugin
    let status: serde_json::Value = serde_json::from_str(&e.read_text(STATUS_FILE).await.unwrap()).unwrap();
    assert_eq!(status["counts"]["notebooks"], 1);
    assert!(status["remarkableFolders"].as_array().unwrap().iter().any(|f| f == "Work"));

    // flow 2: the note is a PDF on the reMarkable
    let listing = e.acc.list().unwrap();
    let trip = listing.docs.get("Obsidian/Notes/Trip").expect("the note was sent").clone();
    assert_eq!(trip.file_type, "pdf");

    // write-back: a page note edited in Obsidian changes the page
    let edited = body.replace("- [ ] milk", "- [x] milk\nnew **line**");
    e.vault.write(page_note, edited.as_bytes(), OLD + 1000).await.unwrap();
    e.run_once().await.unwrap();
    let files = e.acc.files(nb_id).unwrap();
    let raw = files.iter().find(|(k, _)| k.ends_with(".rm")).unwrap().1;
    assert_eq!(rmtext::page_text(raw).unwrap().0, "# Plan\n- [x] milk\nnew line\nHello **there**", "new words go first, their bold follows");
    // the bold follows once its words are there
    for nb in e.notes.notebooks.values_mut() {
        for p in nb.pages.values_mut() {
            p.format_after = Some(1.0);
        }
    }
    e.run_once().await.unwrap();
    let files = e.acc.files(nb_id).unwrap();
    let raw = files.iter().find(|(k, _)| k.ends_with(".rm")).unwrap().1;
    assert_eq!(rmtext::page_text(raw).unwrap().0, "# Plan\n- [x] milk\nnew **line**\nHello **there**");

    // the same page changed on the reMarkable and in the vault before the two met: both kept, then chosen
    let files = e.acc.files(nb_id).unwrap();
    let (rm_name, raw) = files.iter().find(|(k, _)| k.ends_with(".rm")).map(|(k, v)| (k.clone(), v.clone())).unwrap();
    let mut f = rmtext::RmFile::parse(&raw).unwrap();
    rmtext::apply_text(&mut f, "# Plan\n- [x] milk\nnew **line**\nHello **there**\nfrom the tablet", &tablet).unwrap();
    e.acc.put_files(nb_id, &[(rm_name, f.to_bytes())]).unwrap();
    let body = e.read_text(page_note).await.unwrap();
    e.vault.write(page_note, body.replace("Hello **there**", "Hello **there**\nfrom the vault").as_bytes(), OLD + 2000).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.state.conflicts.len(), 1, "{:?}", e.log);
    let c = e.state.conflicts[0].clone();
    assert!(e.read_text(&c.note).await.unwrap().contains("from the tablet"), "the note holds the reMarkable's version");
    assert!(e.read_text(&c.copy).await.unwrap().contains("from the vault"), "the vault's version is beside it");
    e.settle(&c.id, "both").await.unwrap();
    let both = e.read_text(page_note).await.unwrap();
    assert!(both.contains("from the tablet") && both.contains("from the vault"), "{both}");
    assert!(e.state.conflicts.is_empty() && !e.exists(&c.copy));
    // the joined note goes to the reMarkable at the next pass
    e.vault.write(page_note, both.as_bytes(), OLD + 3000).await.unwrap();
    e.run_once().await.unwrap();
    let files = e.acc.files(nb_id).unwrap();
    let raw = files.iter().find(|(k, _)| k.ends_with(".rm")).unwrap().1;
    let now = rmtext::page_text(raw).unwrap().0;
    assert!(now.contains("from the tablet") && now.contains("from the vault"), "{now}");

    // with "join", edits in different places are joined by themselves
    let mut settings = serde_json::json!({"import": {"Work": true}, "send": {"Notes": true}, "conflicts": {"mode": "join"}});
    e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD).await.unwrap();
    let files = e.acc.files(nb_id).unwrap();
    let (rm_name, raw) = files.iter().find(|(k, _)| k.ends_with(".rm")).map(|(k, v)| (k.clone(), v.clone())).unwrap();
    let mut f = rmtext::RmFile::parse(&raw).unwrap();
    let tablet_text = rmtext::page_text(&raw).unwrap().0.replace("# Plan", "# Plan for the week");
    rmtext::apply_text(&mut f, &tablet_text, &tablet).unwrap();
    e.acc.put_files(nb_id, &[(rm_name, f.to_bytes())]).unwrap();
    let body = e.read_text(page_note).await.unwrap();
    e.vault.write(page_note, body.replace("from the vault", "from the vault, edited").as_bytes(), OLD + 4000).await.unwrap();
    e.run_once().await.unwrap();
    assert!(e.state.conflicts.is_empty(), "{:?}", e.log);
    let files = e.acc.files(nb_id).unwrap();
    let raw = files.iter().find(|(k, _)| k.ends_with(".rm")).unwrap().1;
    let now = rmtext::page_text(raw).unwrap().0;
    assert!(now.contains("# Plan for the week") && now.contains("from the vault, edited"), "{now}");
    settings["conflicts"]["mode"] = "ask".into();
    e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD).await.unwrap();

    // editing the note as a notebook, and back
    e.switch_note("Notes/Trip.md", "notebook").await.unwrap();
    let listing = e.acc.list().unwrap();
    let as_nb = listing.docs.get("Obsidian/Notes/Trip").unwrap().clone();
    assert_eq!(as_nb.file_type, "notebook");
    let files = e.acc.files(&as_nb.id).unwrap();
    let (name, raw) = files.iter().find(|(k, _)| k.ends_with(".rm")).map(|(k, v)| (k.clone(), v.clone())).unwrap();
    assert_eq!(rmtext::page_text(&raw).unwrap().0, "# Trip\nPack bags\n\n{table 1: shown in the PDF, edit it in Obsidian}");
    // the tablet types a line
    let mut f = rmtext::RmFile::parse(&raw).unwrap();
    rmtext::apply_text(&mut f, "# Trip\nPack bags\nand a hat\n\n{table 1: shown in the PDF, edit it in Obsidian}", &tablet).unwrap();
    e.acc.put_files(&as_nb.id, &[(name, f.to_bytes())]).unwrap();
    e.run_once().await.unwrap();
    let note = e.read_text("Notes/Trip.md").await.unwrap();
    assert!(note.contains("and a hat") && note.contains("| 1 | 2 |"), "{note}");
    // a named target asked for twice changes nothing the second time, and the document stays the one it was
    let again = e.switch_note("Notes/Trip.md", "notebook").await.unwrap();
    assert_eq!((again.0.as_str(), again.2), ("notebook", false), "{}", again.1);
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Trip"].id, as_nb.id);
    // the PDF it replaced is remembered: a tap on it, on a reMarkable that has not synced since, is answered already
    assert_eq!(e.switched_from(&trip.id), Some(("Notes/Trip.md".to_string(), "notebook")));
    assert_eq!(e.sent_for_doc(&trip.id), None);
    assert!(e.switch_note("Notes/Trip.md", "sideways").await.is_err());
    assert!(e.switch_note("Notes/Trip.md", "pdf").await.unwrap().2);
    let listing = e.acc.list().unwrap();
    assert_eq!(listing.docs.get("Obsidian/Notes/Trip").unwrap().file_type, "pdf");
    let pdf_id = listing.docs["Obsidian/Notes/Trip"].id.clone();
    assert!(!e.switch_note("Notes/Trip.md", "pdf").await.unwrap().2, "Back to PDF twice is one switch");
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Trip"].id, pdf_id);
    assert_eq!(e.switched_from(&as_nb.id), Some(("Notes/Trip.md".to_string(), "pdf")));
    // the first PDF too: a reMarkable that has not synced since either switch may still show it
    assert_eq!(e.switched_from(&trip.id), Some(("Notes/Trip.md".to_string(), "pdf")));
    // from the reMarkable's menu, by document: the held notebook is gone, so a second tap on it changes nothing,
    // in the named form and in the older "toggle"; a document that was never a sent note is none
    for to in ["pdf", "toggle", "notebook"] {
        let (mode, _, changed) = e.switch_document(&as_nb.id, to).await.unwrap().expect("the replaced notebook is known");
        assert_eq!((mode.as_str(), changed), ("pdf", false), "asked for {to}");
    }
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Trip"].id, pdf_id);
    let (mode, _, changed) = e.switch_document(nb_id, "notebook").await.unwrap().unwrap();
    assert!(mode == "notebook" && !changed, "a notebook asked to be a notebook stays as it is");
    assert!(!e.switch_document(&pdf_id, "pdf").await.unwrap().unwrap().2);

    // while everything is paused nothing is switched: a notebook made now would not be kept in step with its note
    e.settings.paused = true;
    let refused = e.switch_note("Notes/Trip.md", "notebook").await.unwrap_err().to_string();
    assert!(refused.contains("paused"), "{refused}");
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Trip"].id, pdf_id);
    e.settings.paused = false;

    // a switch that fails after the copy left the reMarkable: the note is sent again, not taken for deleted there
    e.listing = e.acc.list().unwrap();
    e.acc.delete(&mut e.listing, "Obsidian/Notes/Trip").unwrap();
    e.send_again("Notes/Trip.md");
    // the note was written a moment ago (the line typed on the reMarkable): old enough to go, for the test
    e.refresh_index().await.unwrap();
    e.index.get_mut("Notes/Trip.md").unwrap().mtime = OLD;
    e.run_once().await.unwrap();
    let listing = e.acc.list().unwrap();
    assert_eq!(listing.docs.get("Obsidian/Notes/Trip").map(|n| n.file_type.as_str()), Some("pdf"), "{:?}", e.log);
    assert!(!e.notes["Notes/Trip.md"].dropped && e.state.waiting.is_none(), "{:?}", e.log);

    // handwriting on the PDF comes back into the note itself, as a section at its end
    let trip = listing.docs.get("Obsidian/Notes/Trip").unwrap().clone();
    let content = e.acc.content(&trip.id).unwrap();
    let pid = super::account::pdf_pages(&content).first().map(|p| p.0.clone()).unwrap_or_else(|| "p1".into());
    let mut content = content;
    if content.pointer("/cPages/pages").is_none() {
        content["cPages"] = serde_json::json!({"pages": [{"id": pid, "idx": {"value": "ba"}, "redir": {"value": 0}}]});
    }
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    e.acc.put_files(&trip.id, &[(format!("{}/{pid}.rm", trip.id), ink), (format!("{}.content", trip.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    let whole = e.read_text("Notes/Trip.md").await.unwrap();
    assert!(whole.contains("\n## Handwriting\n\nPage 1\n![[reMarkable/Ink/Notes/Trip/PDF.pdf#page=1]]\n"), "{whole} {:?}", e.log);
    assert!(e.exists("reMarkable/Ink/Notes/Trip/PDF.pdf"));
    // the note stays where it is, and no other note or folder is made for it
    assert!(!e.index.keys().any(|k| k.contains("(ink") || k.starts_with("Notes/Trip/")), "{:?}", e.index.keys().collect::<Vec<_>>());
    // the section is not the note's text: the note is not sent again because of it
    let own = e.read_note("Notes/Trip.md").await.unwrap();
    assert!(!own.contains("Handwriting") && whole.starts_with(&own), "{own}");
    assert_eq!(e.notes["Notes/Trip.md"].hash, e.note_hash("Notes/Trip.md").await.unwrap());
    let sends = |e: &Engine| e.log.iter().filter(|l| l.contains("Send: Notes/Trip.md")).count();
    let before = sends(&e);
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(sends(&e) == before && e.acc.list().unwrap().docs["Obsidian/Notes/Trip"].id == trip.id, "{:?}", e.log);
    assert_eq!(e.read_text("Notes/Trip.md").await.unwrap(), whole, "written once");
    // deleted in Obsidian, the section comes back: the handwriting is still on the reMarkable
    e.vault.write("Notes/Trip.md", own.as_bytes(), OLD + 5).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.read_text("Notes/Trip.md").await.unwrap(), whole, "{:?}", e.log);
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Trip"].id, trip.id, "{:?}", e.log);

    // a note deleted in the vault: its copy, not written on, goes to the reMarkable's trash like any removed document
    e.vault.write("Notes/Gone.md", b"bye", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let gone = e.acc.list().unwrap().docs["Obsidian/Notes/Gone"].id.clone();
    e.vault.delete("Notes/Gone.md").await.unwrap();
    e.run_once().await.unwrap();
    let listing = e.acc.list().unwrap();
    assert!(!listing.docs.contains_key("Obsidian/Notes/Gone"), "{:?}", e.log);
    assert_eq!(st.cached_tree(uid).unwrap().find_doc(&gone).unwrap().meta.parent, "trash", "{:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("Notes/Gone.md is gone): moved to the reMarkable's trash")), "{:?}", e.log);

    // many removals at once wait for an OK
    for k in 0..6 {
        e.vault.write(&format!("Notes/Many {k}.md"), b"x", OLD).await.unwrap();
    }
    e.run_once().await.unwrap();
    for k in 0..6 {
        e.vault.delete(&format!("Notes/Many {k}.md")).await.unwrap();
    }
    e.run_once().await.unwrap();
    let waiting = e.state.waiting.clone().expect("six removals wait");
    assert_eq!(waiting.count, 6);
    assert!(e.acc.list().unwrap().docs.contains_key("Obsidian/Notes/Many 0"));
    e.request("allow", Some(&waiting.id), None, None, "the test").await;
    e.run_once().await.unwrap();
    assert!(e.state.waiting.is_none() && !e.acc.list().unwrap().docs.contains_key("Obsidian/Notes/Many 0"));

    // the notebook deleted on the reMarkable: its notes go to the vault's trash
    st.delete_blob_document(uid, nb_id).unwrap();
    e.run_once().await.unwrap();
    assert!(!e.exists(cover));
    assert!(e.index.keys().any(|p| p.starts_with("reMarkable/Trash/Work/Week/")), "{:?}", e.index.keys().collect::<Vec<_>>());
    assert!(e.state.trash.iter().any(|t| t.from == "reMarkable/Work/Week"), "{:?}", e.state.trash);
    // and come back from there
    let id = e.state.trash.iter().find(|t| t.from == "reMarkable/Work/Week").unwrap().id.clone();
    assert_eq!(e.restore(&id).await.unwrap(), "reMarkable/Work/Week");
    assert!(e.exists(cover));
    e.run_once().await.unwrap();

    // archiving: a sent note's copy and a notebook go to the server's archive, and the vault keeps their notes
    e.vault.write("Notes/Shelf.md", b"to the archive", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert!(e.acc.list().unwrap().docs.contains_key("Obsidian/Notes/Shelf"));
    e.request("archive", Some("Notes/Shelf.md"), None, None, "the test").await;
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(!e.acc.list().unwrap().docs.contains_key("Obsidian/Notes/Shelf"), "{:?}", e.log);
    assert!(e.exists("Notes/Shelf.md") && e.notes["Notes/Shelf.md"].archived, "the note stays and is not sent again");
    let month = "22222222-0000-0000-0000-000000000003";
    st.create_from_rmdoc(uid, &work.id, &notebook_zip(month, "Month", &work.id, &page), None).unwrap();
    e.run_once().await.unwrap();
    let month_cover = "reMarkable/Work/Month/Month.md";
    assert!(e.exists(month_cover), "{:?}", e.log);
    let trash_before = e.state.trash.len();
    let msg = e.archive_doc(month).unwrap();
    assert!(msg.contains("archive"), "{msg}");
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(e.exists(month_cover) && e.state.trash.len() == trash_before && e.state.waiting.is_none(), "the notebook's notes stay: {:?}", e.log);
    st.restore_document(uid, month).expect("the notebook is in the server's archive");
    // restored from the archive: both sync again, and the note switches to a notebook as before
    let shelf = e.notes["Notes/Shelf.md"].id.clone().unwrap();
    st.restore_document(uid, &shelf).expect("the note's copy is in the server's archive");
    e.run_once().await.unwrap();
    assert!(!e.notes["Notes/Shelf.md"].dropped && !e.notes["Notes/Shelf.md"].archived, "{:?}", e.log);
    assert!(!e.notes.notebooks[month].archived && e.exists(month_cover));
    assert_eq!(e.sent_for_doc(&shelf).as_deref(), Some("Notes/Shelf.md"));
    assert_eq!(e.switch_note("Notes/Shelf.md", "toggle").await.unwrap().0, "notebook");

    // archived while it is a notebook, then restored: it comes back as the notebook it was, and switches back
    e.run_once().await.unwrap();
    let nb = e.notes["Notes/Shelf.md"].id.clone().unwrap();
    e.archive_doc(&nb).unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(e.notes["Notes/Shelf.md"].archived, "the edit loop leaves an archived notebook alone: {:?}", e.log);
    st.restore_document(uid, &nb).unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.sent_for_doc(&nb).as_deref(), Some("Notes/Shelf.md"), "{:?}", e.log);
    assert_eq!(e.switch_note("Notes/Shelf.md", "toggle").await.unwrap().0, "pdf");

    // handwriting on a note edited as a notebook comes into the note too, as page images
    let note = "Notes/Draw.md";
    let svg = "reMarkable/Ink/Notes/Draw/Notebook page 02.svg";
    let shows_notebook = |text: &str, both: bool| text.contains(&format!("{}age 2\n![[{svg}]]\n", if both { "Notebook, p" } else { "P" }));
    e.vault.write(note, b"Draw here", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    e.run_once().await.unwrap();
    let draw = e.acc.list().unwrap().docs["Obsidian/Notes/Draw"].clone();
    assert_eq!(draw.file_type, "notebook");
    let mut content = e.acc.content(&draw.id).unwrap();
    let pid = "dddddddd-0000-0000-0000-000000000001";
    content["cPages"]["pages"].as_array_mut().unwrap().push(serde_json::json!({"id": pid, "idx": {"timestamp": "1:2", "value": "bz"}}));
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    e.acc.put_files(&draw.id, &[(format!("{}/{pid}.rm", draw.id), ink), (format!("{}.content", draw.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    let whole = e.read_text(note).await.unwrap();
    assert!(e.exists(svg) && shows_notebook(&whole, false), "{whole} {:?} {:?}", e.log, e.index.keys().filter(|k| k.contains("Draw")).collect::<Vec<_>>());
    // the note stays where it is, with its own text, and the notebook stays in step with that text
    assert!(e.read_note(note).await.unwrap() == "Draw here" && !e.index.keys().any(|k| k.starts_with("Notes/Draw/") || k.contains("(ink")), "{:?}", e.index.keys().filter(|k| k.contains("Draw")).collect::<Vec<_>>());
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(e.read_text(note).await.unwrap() == whole && !e.log.iter().any(|l| l.contains("Draw") && (l.contains("edits are in the note") || l.contains("ERROR"))), "{:?}", e.log);

    // Back to PDF puts the notebook away: the PDF shows it as it was, and its handwriting stays in the note
    let (to, _, _) = e.switch_note(note, "toggle").await.unwrap();
    assert_eq!(to, "pdf");
    let docs = e.acc.list().unwrap().docs;
    assert!(docs["Obsidian/Notes/Draw"].file_type == "pdf" && !docs.keys().any(|k| k.contains("Draw (notebook")), "{:?}", docs.keys().collect::<Vec<_>>());
    e.run_once().await.unwrap();
    let pdf_doc = e.acc.list().unwrap().docs["Obsidian/Notes/Draw"].clone();
    let pdf = e.acc.files(&pdf_doc.id).unwrap().into_iter().find(|(k, _)| k.ends_with(".pdf")).unwrap().1;
    assert_eq!(lopdf::Document::load_mem(&pdf).unwrap().get_pages().len(), 2, "the notebook's two pages: {:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("a PDF again with your handwriting on it")), "{:?}", e.log);
    assert!(e.exists(svg) && shows_notebook(&e.read_text(note).await.unwrap(), false) && !e.index.keys().any(|k| k.contains("(ink")), "the notebook's handwriting stays in the note: {:?}", e.log);
    // the note unchanged, switching again brings the same notebook back, with its ink, and nothing is doubled
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    let docs = e.acc.list().unwrap().docs;
    let back = docs["Obsidian/Notes/Draw"].clone();
    assert!(back.file_type == "notebook" && e.acc.files(&back.id).unwrap().keys().any(|k| k.contains(pid)), "{:?}", e.log);
    assert!(!docs.keys().any(|k| k.contains("Draw (")), "no copy beside it: {:?}", docs.keys().collect::<Vec<_>>());
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert_eq!(e.read_text(note).await.unwrap(), whole, "{:?}", e.log);
    assert!(!e.log.iter().any(|l| l.contains("Draw") && (l.contains("no longer sent") || l.contains("ERROR"))), "{:?}", e.log);
    // while it is put away the notebook is kept with the note's record, not in the archive the user sees
    assert_eq!(e.switch_note(note, "toggle").await.unwrap().0, "pdf");
    e.run_once().await.unwrap();
    let key = e.notes[note].key.clone();
    assert!(e.notes.kept(&key, "notebook").is_some() && st.restore_document(uid, &back.id).is_err(), "{:?}", e.log);
    // edited in Obsidian meanwhile, the same notebook still comes back with its handwriting, and takes the new text
    e.vault.write(note, b"Draw here, and more", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    for _ in 0..3 {
        e.run_once().await.unwrap();
    }
    let again = e.acc.list().unwrap().docs["Obsidian/Notes/Draw"].clone();
    let files = e.acc.files(&again.id).unwrap();
    assert!(again.id == back.id && files.keys().any(|k| k.contains(pid)) && e.notes.kept(&key, "notebook").is_none(), "the same notebook, with its handwriting: {:?}", e.log);
    let typed = files.iter().filter(|(k, _)| k.ends_with(".rm") && !k.contains(pid)).map(|(_, raw)| rmtext::page_text(raw).unwrap().0).collect::<Vec<_>>().join("|");
    assert_eq!(typed, "Draw here, and more", "{:?}", e.log);
    assert!(e.read_note(note).await.unwrap() == "Draw here, and more" && shows_notebook(&e.read_text(note).await.unwrap(), false) && e.exists(svg), "{:?}", e.log);
    assert!(!e.index.keys().any(|k| k.contains("Draw (copy")) && !e.log.iter().any(|l| l.contains("Draw") && (l.contains("no longer sent") || l.contains("ERROR"))), "{:?}", e.log);
    assert_eq!(e.switch_note(note, "toggle").await.unwrap().0, "pdf");
    assert!(e.notes.kept(&key, "notebook").is_some(), "{:?}", e.log);

    // a PDF written on, switched to a notebook: the PDF is kept with the note's record, its handwriting is in the
    // notebook on a page of its own, and no copy stays on the reMarkable
    e.run_once().await.unwrap();
    let pdf_doc = e.acc.list().unwrap().docs["Obsidian/Notes/Draw"].clone();
    let mut content = e.acc.content(&pdf_doc.id).unwrap();
    let pid2 = "dddddddd-0000-0000-0000-000000000002";
    content["cPages"] = serde_json::json!({"pages": [{"id": pid2, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}}]});
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    e.acc.put_files(&pdf_doc.id, &[(format!("{}/{pid2}.rm", pdf_doc.id), ink), (format!("{}.content", pdf_doc.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    let on_pdf = "PDF, page 1\n![[reMarkable/Ink/Notes/Draw/PDF.pdf#page=1]]\n";
    let both = e.read_text(note).await.unwrap();
    assert!(both.contains(on_pdf) && shows_notebook(&both, true) && both.find("PDF, page 1") < both.find("Notebook, page 2"), "the form on the reMarkable first: {both}");
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    let docs = e.acc.list().unwrap().docs;
    assert!(docs["Obsidian/Notes/Draw"].file_type == "notebook" && !docs.keys().any(|k| k.contains("Draw (")), "{:?} {:?}", docs.keys().collect::<Vec<_>>(), e.log);
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let after = e.read_text(note).await.unwrap();
    // what was written on the PDF is a page of the notebook now, after its own, and is shown as that
    assert!(!after.contains("PDF.pdf") && shows_notebook(&after, false) && after.contains("Page 3\n![[reMarkable/Ink/Notes/Draw/Notebook page 03.svg]]") && !e.exists("reMarkable/Ink/Notes/Draw/PDF.pdf"), "{after} {:?}", e.log);
    assert!(!e.index.keys().any(|k| k.starts_with("Notes/Draw/") || k.contains("(ink")), "{:?}", e.index.keys().filter(|k| k.contains("Draw")).collect::<Vec<_>>());
    assert!(e.notes.kept(&key, "pdf").is_some() && st.restore_document(uid, &pdf_doc.id).is_err(), "the PDF written on is kept with the note's record: {:?}", e.log);
    // the note deleted in the vault: what was kept with its record is not deleted, it goes to the server's archive
    e.vault.delete(note).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(!e.notes.contains_key(note) && e.notes.kept(&key, "pdf").is_none(), "{:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("Archive:")), "the PDF written on is in the server's archive: {:?}", e.log);

    // handwriting on a note's PDF stays on the PDF: when the note changes, and through a switch and back
    let note = "Notes/Carry.md";
    let doc_at = "Obsidian/Notes/Carry";
    let on_pdf = "reMarkable/Ink/Notes/Carry/PDF.pdf";
    e.vault.write(note, b"Carry this", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let first = e.acc.list().unwrap().docs[doc_at].clone();
    let key = e.notes[note].key.clone();
    let (written, added) = ("cccccccc-0000-0000-0000-000000000001", "cccccccc-0000-0000-0000-000000000002");
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut content = e.acc.content(&first.id).unwrap();
    content["cPages"] = serde_json::json!({"pages": [{"id": written, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}, "verticalScroll": {"timestamp": "1:3", "value": 7}}],
        "uuids": [{"first": "aaaaaaaa-0000-0000-0000-00000000000a", "second": 1}]});
    e.acc.put_files(&first.id, &[(format!("{}/{written}.rm", first.id), ink.clone()), (format!("{}.content", first.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    assert!(e.read_text(note).await.unwrap().contains(&format!("Page 1\n![[{on_pdf}#page=1]]")), "{:?}", e.log);
    // the note changes: the new PDF has the handwriting, on the same page, and nothing is left behind
    e.vault.write(note, b"Carry this, and that", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let second = e.acc.list().unwrap().docs[doc_at].clone();
    let files = e.acc.files(&second.id).unwrap();
    assert!(second.id != first.id && second.file_type == "pdf" && files.get(&format!("{}/{written}.rm", second.id)) == Some(&ink), "{:?}", e.log);
    let content = e.acc.content(&second.id).unwrap();
    let page = &content["cPages"]["pages"][0];
    assert!(page["id"] == written && page["redir"]["value"] == 0 && page["verticalScroll"]["value"] == 7 && content["cPages"]["pages"].as_array().unwrap().len() == 1, "{content}");
    assert!(content["cPages"]["uuids"][0]["first"] == "aaaaaaaa-0000-0000-0000-00000000000a" && content["pageCount"] == 1 && content.get("pages").is_none(), "{content}");
    assert!(e.log.iter().any(|l| l.contains("Notes/Carry.md: updated; what you wrote on the PDF is on this one too, page for page")), "{:?}", e.log);
    // the copy it follows holds nothing the new one does not, page file for page file, so it is not kept (one that
    // does is: see only_earlier_pdfs_with_something_of_their_own_are_kept)
    let aside = e.notes.kept_list(&key);
    assert!(e.notes.kept(&key, "pdf").is_none() && aside.is_empty() && st.restore_document(uid, &first.id).is_err(), "{aside:?} {:?}", e.log);
    assert_eq!(e.acc.files(&second.id).unwrap().get(&format!("{}/{written}.rm", second.id)), Some(&ink));
    let docs = e.acc.list().unwrap().docs;
    assert!(!docs.keys().any(|k| k.contains("Carry") && k != doc_at), "{:?}", docs.keys().collect::<Vec<_>>());
    e.run_once().await.unwrap();
    assert!(e.read_text(note).await.unwrap().contains(&format!("Page 1\n![[{on_pdf}#page=1]]")) && e.read_note(note).await.unwrap() == "Carry this, and that", "{:?}", e.log);
    // Edit as notebook and Back to PDF: the handwriting is on the PDF again
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    assert!(e.notes.kept(&key, "pdf").is_some(), "{:?}", e.log);
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note(note, "toggle").await.unwrap().0, "pdf");
    let third = e.acc.list().unwrap().docs[doc_at].clone();
    assert!(third.file_type == "pdf" && e.acc.files(&third.id).unwrap().contains_key(&format!("{}/{written}.rm", third.id)) && e.notes.kept(&key, "pdf").is_none(), "{:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("Notes/Carry.md: a PDF again; what you wrote on the PDF is on this one too, page for page")), "{:?}", e.log);
    e.run_once().await.unwrap();
    // a page added on the reMarkable between the PDF's own has no page on a new PDF: what is written on it stays
    // in the note, and the PDF it is on stays with the note's record
    let mut content = e.acc.content(&third.id).unwrap();
    content["cPages"]["pages"].as_array_mut().unwrap().push(serde_json::json!({"id": added, "idx": {"timestamp": "1:2", "value": "bb"}}));
    e.acc.put_files(&third.id, &[(format!("{}/{added}.rm", third.id), ink.clone()), (format!("{}.content", third.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    assert!(e.read_text(note).await.unwrap().contains(&format!("Page 2\n![[{on_pdf}#page=2]]")), "{:?}", e.log);
    e.vault.write(note, b"Carry this, that and more", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let fourth = e.acc.list().unwrap().docs[doc_at].clone();
    let files = e.acc.files(&fourth.id).unwrap();
    assert!(files.contains_key(&format!("{}/{written}.rm", fourth.id)) && !files.keys().any(|k| k.contains(added)), "{:?}", e.log);
    assert!(e.notes.kept(&key, "pdf").is_some(), "{:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("what you wrote on page 2 has no page on this PDF: it stays in the note under Earlier PDF")), "{:?}", e.log);
    e.run_once().await.unwrap();
    let text = e.read_text(note).await.unwrap();
    let earlier = "reMarkable/Ink/Notes/Carry/Earlier PDF.pdf";
    assert!(text.contains(&format!("PDF, page 1\n![[{on_pdf}#page=1]]")) && text.contains(&format!("Earlier PDF, page 2\n![[{earlier}#page=2]]")) && e.exists(earlier) && e.exists(on_pdf), "{text} {:?}", e.log);
    // what is kept with the note is listed, and goes to the archive when asked
    let list = e.notes.kept_list(&key);
    // the PDFs before it are not: all that was written on them is on the ones that followed
    assert!(list.len() == 1 && list[0].0 == "pdf" && e.log.iter().any(|l| l.contains("Versions: Notes/Carry.md: 1 earlier PDF(s) are no longer kept")), "{list:?} {:?}", e.log);
    assert!(e.kept_to_archive(note, "notebook").is_err() && e.kept_to_archive(note, "../pdf").is_err() && e.kept_to_archive("Notes/Nope.md", "pdf").is_err());
    // downloaded, it is the whole document: an .rmdoc with the PDF and what was written on it
    let (file, data) = e.kept_file(note, "pdf").unwrap();
    let mut zr = zip::ZipArchive::new(std::io::Cursor::new(data)).unwrap();
    let inside: Vec<String> = (0..zr.len()).map(|i| zr.by_index(i).unwrap().name().unwrap().to_string()).collect();
    assert!(file == "Carry (pdf).rmdoc" && inside.contains(&format!("{}.pdf", third.id)) && inside.contains(&format!("{}/{added}.rm", third.id)), "{file} {inside:?}");
    assert!(e.kept_file(note, "notebook").is_err() && e.kept_file(note, "../../config").is_err() && e.kept_file("Notes/Nope.md", "pdf").is_err());
    assert_eq!(e.kept_to_archive(note, "pdf").unwrap(), "Carry");
    assert!(e.notes.kept_list(&key).iter().all(|k| k.0.starts_with("pdf-")) && e.acc.list().unwrap().docs[doc_at].id == fourth.id, "{:?}", e.log);
    st.delete_archived(uid, &third.id).expect("the PDF with the added page is in the server's archive");
    // the note deleted: the drawing of its document leaves the vault with it. What an earlier document held stays:
    // it is the only copy that can be looked at (finding 4)
    e.vault.delete(note).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(e.exists(earlier) && !e.exists(on_pdf) && !e.state.shown.contains_key(&key), "{:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("the 1 drawing(s) of earlier documents stay in the vault")), "{:?}", e.log);

    // passes that find nothing changed write neither the state nor the note records, and read no vault file
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let written = |e: &Engine| (e.state_writes.load(std::sync::atomic::Ordering::Relaxed), e.notes.writes.load(std::sync::atomic::Ordering::Relaxed));
    let before = written(&e);
    e.read_paths.lock().clear();
    for _ in 0..3 {
        e.run_once().await.unwrap();
    }
    let read: Vec<String> = e.read_paths.lock().clone();
    assert!(read.is_empty() && e.notes.notebooks.values().any(|n| !n.pages.is_empty()), "passes that find nothing changed read no file of the vault: {read:?}");
    assert!(!e.notes.is_empty() && written(&e) == before, "{:?} then {:?}: {:?}", before, written(&e), e.log.iter().rev().take(6).collect::<Vec<_>>());

    // a notebook page waiting for its formatting step is in the records, and the next pass is timed by it
    let waits = e.next_due();
    let (id, mut nb) = e.notes.notebooks.iter().find(|(_, n)| !n.pages.is_empty()).map(|(k, v)| (k.clone(), v.clone())).expect("a notebook with pages is recorded");
    assert!(e.state.notebooks.is_empty());
    let page = nb.pages.keys().next().unwrap().clone();
    nb.pages.get_mut(&page).unwrap().format_after = Some(super::state::now());
    let was = e.notes.notebooks.insert(id.clone(), nb).unwrap();
    // a step that is due makes the next pass come in half a second (sooner only when something else is due sooner)
    let want = waits.map_or(0.5, |w| w.min(0.5));
    assert!(e.next_due().is_some_and(|s| (s - want).abs() < 0.1), "{waits:?} {:?}", e.next_due());
    e.notes.notebooks.insert(id, was);

    // a note's hash is worked out once per revision, and again when what it depends on changes
    let (note, image) = ("Notes/Hashed.md", "Notes/pic.png");
    e.vault.write(note, b"Look\n\n![[pic.png]]\n", OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    let reads = |e: &Engine| e.vault_reads.load(std::sync::atomic::Ordering::Relaxed);
    let first = e.note_hash(note).await.unwrap();
    let n = reads(&e);
    assert!(e.note_hash(note).await.unwrap() == first && reads(&e) == n, "the same revision is not read again");
    // the image it shows arrives
    e.vault.write(image, b"\x89PNG one", OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    let with_image = e.note_hash(note).await.unwrap();
    assert!(with_image != first && reads(&e) > n);
    let n = reads(&e);
    assert!(e.note_hash(note).await.unwrap() == with_image && reads(&e) == n);
    // the image changes
    e.vault.write(image, b"\x89PNG two, larger", OLD + 5000).await.unwrap();
    e.refresh_index().await.unwrap();
    let changed_image = e.note_hash(note).await.unwrap();
    assert_ne!(changed_image, with_image);
    // the text size changes
    e.settings.text_size = "large".into();
    let large = e.note_hash(note).await.unwrap();
    assert_ne!(large, changed_image);
    e.settings.text_size = "medium".into();
    assert_eq!(e.note_hash(note).await.unwrap(), changed_image);
    // the note changes
    e.vault.write(note, b"Look again\n\n![[pic.png]]\n", OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    assert_ne!(e.note_hash(note).await.unwrap(), changed_image);
    e.vault.delete(note).await.unwrap();
    e.vault.delete(image).await.unwrap();
    e.refresh_index().await.unwrap();

    // a note ending in empty lines: the reMarkable shows the page without them
    e.vault.write("Notes/Blank.md", b"Line\n\n", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note("Notes/Blank.md", "notebook").await.unwrap().0, "notebook");
    e.run_once().await.unwrap();
    assert!(!e.log.iter().any(|l| l.contains("Blank.md") && l.contains("ERROR")), "{:?}", e.log);
    assert_eq!(e.switch_note("Notes/Blank.md", "toggle").await.unwrap().0, "pdf");

    // an empty note edits as a notebook too
    e.vault.write("Notes/Empty.md", b"", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note("Notes/Empty.md", "notebook").await.map_err(|x| format!("{x} {:?}", e.log)).unwrap().0, "notebook");
    e.run_once().await.unwrap();
    assert!(!e.log.iter().any(|l| l.contains("Empty.md") && l.contains("ERROR")), "{:?}", e.log);

    // Back to PDF asked for before a pass has brought the notebook's handwriting into the note: the switch brings it
    e.vault.write("Notes/Quick.md", b"Quick", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note("Notes/Quick.md", "notebook").await.unwrap().0, "notebook");
    let quick = e.acc.list().unwrap().docs["Obsidian/Notes/Quick"].clone();
    let mut content = e.acc.content(&quick.id).unwrap();
    let pid3 = "dddddddd-0000-0000-0000-000000000003";
    content["cPages"]["pages"].as_array_mut().unwrap().push(serde_json::json!({"id": pid3, "idx": {"timestamp": "1:2", "value": "bz"}}));
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    e.acc.put_files(&quick.id, &[(format!("{}/{pid3}.rm", quick.id), ink), (format!("{}.content", quick.id), content.to_string().into_bytes())]).unwrap();
    e.refresh_index().await.unwrap();
    e.listing = e.acc.list().unwrap();
    let (to, _, changed) = e.switch_document(&quick.id, "pdf").await.unwrap().expect("the notebook of a sent note");
    assert!(to == "pdf" && changed, "{:?}", e.log);
    let quick_note = "Notes/Quick.md";
    assert!(e.exists(quick_note) && !e.index.keys().any(|k| k.starts_with("Notes/Quick/")), "the note stays where it is: {:?}", e.index.keys().filter(|k| k.contains("Quick")).collect::<Vec<_>>());
    let record = e.notes[quick_note].clone();
    assert!(record.shelf.as_ref().is_some_and(|s| s.notebook == quick.id) && record.replaced.as_deref() == Some(quick.id.as_str()), "the note's record has the switch: {:?}", e.log);
    let as_pdf = e.acc.list().unwrap().docs["Obsidian/Notes/Quick"].clone();
    assert!(as_pdf.file_type == "pdf" && record.id.as_deref() == Some(as_pdf.id.as_str()), "{:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("Notes/Quick.md: a PDF again with your handwriting on it")), "{:?}", e.log);
    // the handwriting was drawn into the note before the notebook left
    assert!(e.read_text(quick_note).await.unwrap().contains("![[reMarkable/Ink/Notes/Quick/Notebook page 02.svg]]"), "{:?}", e.log);
    // a second tap on the notebook, still shown by a reMarkable that has not synced: nothing is put away again, and
    // the PDF with the handwriting stays
    let (to, _, changed) = e.switch_document(&quick.id, "pdf").await.unwrap().expect("the replaced notebook is known");
    assert!(to == "pdf" && !changed, "{:?}", e.log);
    e.run_once().await.unwrap();
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Quick"].id, as_pdf.id, "{:?}", e.log);
    assert!(!e.log.iter().any(|l| l.contains("Quick") && (l.contains("no longer sent") || l.contains("ERROR"))), "{:?}", e.log);
    // the same for a PDF written on, switched to a notebook before a pass has brought its handwriting back
    e.vault.write("Notes/Swift.md", b"Swift", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let swift = e.acc.list().unwrap().docs["Obsidian/Notes/Swift"].clone();
    let mut content = e.acc.content(&swift.id).unwrap();
    let pid4 = "dddddddd-0000-0000-0000-000000000004";
    content["cPages"] = serde_json::json!({"pages": [{"id": pid4, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}}]});
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    e.acc.put_files(&swift.id, &[(format!("{}/{pid4}.rm", swift.id), ink), (format!("{}.content", swift.id), content.to_string().into_bytes())]).unwrap();
    e.refresh_index().await.unwrap();
    e.listing = e.acc.list().unwrap();
    let (to, _, changed) = e.switch_document(&swift.id, "notebook").await.unwrap().expect("the PDF of a sent note");
    assert!(to == "notebook" && changed, "{:?}", e.log);
    assert!(e.exists("Notes/Swift.md") && e.notes.keys().filter(|k| k.contains("Swift")).count() == 1 && e.notes["Notes/Swift.md"].notebook(), "one record, on the note where it is: {:?} {:?}", e.log, e.notes.keys().collect::<Vec<_>>());
    assert!(e.read_text("Notes/Swift.md").await.unwrap().contains("![[reMarkable/Ink/Notes/Swift/PDF.pdf#page=1]]"), "{:?}", e.log);
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Swift"].file_type, "notebook", "{:?}", e.log);
    assert!(!e.log.iter().any(|l| l.contains("Swift") && (l.contains("no longer sent") || l.contains("ERROR"))), "{:?}", e.log);

    // the plugin's Edit as notebook on a note written a moment ago, which is not sent yet: the switch waits for the
    // send and follows it in the same pass, and the request is done only then
    let fresh = (super::state::now() * 1000.0) as i64;
    e.vault.write("Notes/Late.md", b"Late", fresh).await.unwrap();
    let mut settings: serde_json::Value = serde_json::from_slice(&e.read(SETTINGS_FILE).await.unwrap()).unwrap();
    settings["requests"] = serde_json::json!([{"id": "late-1", "type": "switch", "target": "Notes/Late.md", "to": "notebook"}, {"id": "far-1", "type": "switch", "target": "Elsewhere/Far.md", "to": "notebook"}]);
    e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD + 1).await.unwrap();
    e.vault.write("Elsewhere/Far.md", b"Far", OLD).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(!e.state.done.iter().any(|d| d == "late-1") && !e.notes.contains_key("Notes/Late.md"), "{:?}", e.log);
    assert_eq!(e.log.iter().filter(|l| l.contains("Notes/Late.md: not on the reMarkable yet")).count(), 1, "said once: {:?}", e.log);
    // a note in a folder that is not sent does not wait: it is refused at once
    assert!(e.state.done.iter().any(|d| d == "far-1") && e.log.iter().any(|l| l.contains("Elsewhere/Far.md: could not be switched")), "{:?}", e.log);
    e.vault.write("Notes/Late.md", b"Late, settled", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert!(e.state.done.iter().any(|d| d == "late-1"), "{:?}", e.log);
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Late"].file_type, "notebook", "{:?}", e.log);
    assert!(e.notes["Notes/Late.md"].notebook() && e.log.iter().any(|l| l.contains("Notes/Late.md: a notebook on the reMarkable, asked for from the plugin")), "{:?}", e.log);
}

#[tokio::test]
async fn folders_and_what_no_longer_syncs() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "bob";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let work = st.create_blob_folder(uid, "Work", "").unwrap();
    let nb_id = "33333333-0000-0000-0000-000000000001";
    let tablet = uuid::Uuid::parse_str("aaaaaaaa-0000-0000-0000-000000000000").unwrap();
    let page = rmtext::page_with_text("Hello", &tablet).unwrap();
    st.create_from_rmdoc(uid, &work.id, &notebook_zip(nb_id, "Week", &work.id, &page), None).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();

    // a folder of your own holding one note of its name is a folder, not part of the top level
    let settings = serde_json::json!({"import": {"Work": true}, "send": {"": true, "Notes": true}});
    e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD).await.unwrap();
    e.vault.write("Top.md", b"top", OLD).await.unwrap();
    e.vault.write("Orange/Orange.md", b"orange", OLD).await.unwrap();
    e.vault.write("Notes/Kept.md", b"kept", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let docs = e.acc.list().unwrap().docs;
    assert!(docs.contains_key("Obsidian/Top") && !docs.keys().any(|p| p.contains("Orange")), "{:?}", docs.keys().collect::<Vec<_>>());
    assert!(e.vault_folders().contains("Orange"), "Orange is offered as a folder of its own");
    // the inbox the reMarkable sends to is not offered, nor sent when it was chosen before
    e.vault.write("Inbox/reMarkable/Shared page.md", b"from the tablet", OLD).await.unwrap();
    e.vault.write("Inbox/Mine.md", b"mine", OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    assert!(!e.vault_folders().iter().any(|f| f == "Inbox" || f.starts_with("Inbox/")), "{:?}", e.vault_folders());
    assert!(super::engine::in_inbox("Inbox/Mine.md") && !super::engine::in_inbox("Inboxes/Mine.md"));

    // copies deleted with "keep the original": listed as no longer synced
    let kept = docs["Obsidian/Notes/Kept"].id.clone();
    st.delete_blob_document(uid, &kept).unwrap();
    for f in e.under("reMarkable/Work/Week") {
        e.vault.delete(&f).await.unwrap();
    }
    e.run_once().await.unwrap();
    let listed = |e: &Engine| e.status_value()["notSynced"].as_array().map(|a| a.len()).unwrap_or(0);
    assert_eq!(listed(&e), 2, "{:?}", e.log);
    // and gone from that list once their folder is switched off
    let settings = serde_json::json!({"import": {"Work": false}, "send": {"": true, "Notes": false}});
    e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(listed(&e), 0, "{:?} {:?}", e.status_value()["notSynced"], e.log);

    // a chosen folder whose notes are all deleted is no longer chosen
    let settings = serde_json::json!({"import": {"Work": false}, "send": {"": true, "Orange": true}});
    e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert!(e.acc.list().unwrap().docs.contains_key("Obsidian/Orange/Orange"));
    e.vault.delete("Orange/Orange.md").await.unwrap();
    e.run_once().await.unwrap();
    assert!(!e.settings.send.contains_key("Orange") && e.settings.send.get("") == Some(&true), "{:?} {:?}", e.settings.send, e.log);
    // and a reMarkable folder deleted there likewise
    st.delete_blob_document(uid, nb_id).unwrap();
    st.delete_blob_document(uid, &work.id).unwrap();
    e.run_once().await.unwrap();
    assert!(!e.settings.import.contains_key("Work"), "{:?}", e.settings.import);
}

/// What the data-loss review of the one-note layout found, each as the flow that lost something.
#[tokio::test]
async fn nothing_written_is_lost() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "carol";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    let settings = serde_json::json!({"send": {"Notes": true}});
    e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD).await.unwrap();
    // a note that stays, so the folder is never empty
    e.vault.write("Notes/Stays.md", b"Stays", OLD).await.unwrap();

    // a page file this server cannot read, on a note's PDF, goes onto the next PDF as it is and stays kept
    // (finding 1: it was in neither list, and the only copy was deleted)
    let (note, doc_at) = ("Notes/Sealed.md", "Obsidian/Notes/Sealed");
    e.vault.write(note, b"Sealed", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let first = e.acc.list().unwrap().docs[doc_at].clone();
    let key = e.notes[note].key.clone();
    let page = "dddddddd-0000-0000-0000-000000000001";
    let sealed = b"reMarkable .lines file, version=9          and what follows no server reads".to_vec();
    let mut content = e.acc.content(&first.id).unwrap();
    content["cPages"] = serde_json::json!({"pages": [{"id": page, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}}]});
    e.acc.put_files(&first.id, &[(format!("{}/{page}.rm", first.id), sealed.clone()), (format!("{}.content", first.id), content.to_string().into_bytes())]).unwrap();
    e.vault.write(note, b"Sealed, and edited", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let second = e.acc.list().unwrap().docs[doc_at].clone();
    assert!(second.id != first.id && e.acc.files(&second.id).unwrap().get(&format!("{}/{page}.rm", second.id)) == Some(&sealed), "{:?}", e.log);
    // the page file is on the new PDF byte for byte, so the PDF it was on holds nothing more and is not kept
    let list = e.notes.kept_list(&key);
    assert!(list.is_empty(), "{list:?} {:?}", e.log);
    // whether a document is written on is never guessed (finding 12)
    assert!(e.acc.annotated(&second.id).unwrap() && e.acc.annotated("no-such-document").is_err());
    assert!(e.remove_remarkable_doc(doc_at, true).is_ok());
    e.vault.delete(note).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }

    // a note keeps its key through Edit as notebook, also when the record of the notebook put away carries another
    // (finding 2: a state from before the keys gave each a new one, and what was kept under the note's was swept)
    let note = "Notes/Keyed.md";
    e.vault.write(note, b"Keyed", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let key = e.notes[note].key.clone();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    e.run_once().await.unwrap();
    let nb = e.acc.list().unwrap().docs["Obsidian/Notes/Keyed"].clone();
    let mut content = e.acc.content(&nb.id).unwrap();
    let pid = "eeeeeeee-0000-0000-0000-000000000001";
    content["cPages"]["pages"].as_array_mut().unwrap().push(serde_json::json!({"id": pid, "idx": {"timestamp": "1:2", "value": "bz"}}));
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    e.acc.put_files(&nb.id, &[(format!("{}/{pid}.rm", nb.id), ink), (format!("{}.content", nb.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note(note, "toggle").await.unwrap().0, "pdf");
    e.run_once().await.unwrap();
    let svg = "reMarkable/Ink/Notes/Keyed/Notebook page 02.svg";
    assert!(e.exists(svg) && e.notes.kept(&key, "notebook").is_some(), "{:?}", e.log);
    e.notes.get_mut(note).unwrap().shelf.as_mut().expect("the notebook is put away").record.key = "11111111-2222-4333-8444-555555555555".into();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    assert!(e.notes[note].key == key && e.notes[note].notebook() && e.log.iter().any(|l| l.contains("Keyed.md: your notebook is back")), "{:?}", e.log);
    e.run_once().await.unwrap();
    // what the note's section shows is still looked after under the same key
    assert!(e.notes[note].key == key && e.exists(svg) && e.state.shown.contains_key(&key) && e.state.shown.len() == e.notes.len().min(e.state.shown.len()), "{:?}", e.log);
    assert!(e.acc.files(&e.notes[note].id.clone().unwrap()).unwrap().keys().any(|k| k.ends_with(&format!("{pid}.rm"))), "the notebook that came back is the one written in");
    e.vault.delete(note).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }

    // an edit that reached the vault after the pass read the note is never written over (finding 5)
    let note = "Notes/Raced.md";
    e.vault.write(note, b"As the pass read it", OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    e.vault.write(note, b"Typed on the phone a moment ago", OLD + 1000).await.unwrap();
    let refused = e.write(note, b"What the server made of the old text").await.unwrap_err().to_string();
    assert!(refused.contains(super::vault::CHANGED), "{refused}");
    assert!(e.delete(note).await.is_err() && e.rename(note, "Notes/Raced 2.md").await.is_err());
    e.refresh_index().await.unwrap();
    assert!(e.read_text(note).await.unwrap() == "Typed on the phone a moment ago" && !e.exists("Notes/Raced 2.md"));
    // a file made there since the pass looked is not written over either; read again, it is the server's to write
    e.vault.write("Notes/Raced new.md", b"Made on the phone", OLD).await.unwrap();
    assert!(e.write("Notes/Raced new.md", b"The server's").await.is_err());
    e.refresh_index().await.unwrap();
    assert!(e.read_text("Notes/Raced new.md").await.unwrap() == "Made on the phone" && e.write(note, b"Read, then written").await.unwrap());
    e.delete(note).await.unwrap();
    e.delete("Notes/Raced new.md").await.unwrap();
}

/// What is written on a note's PDF goes into its notebook as pages added after the text, and back onto the PDF with
/// what was changed there.
#[tokio::test]
async fn pdf_handwriting_goes_into_the_notebook_and_back() {
    use rmapi::ink::{read_strokes, write_strokes};
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "dave";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();

    let (note, doc_at) = ("Notes/Pages.md", "Obsidian/Notes/Pages");
    e.vault.write(note, b"Pages", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let first = e.acc.list().unwrap().docs[doc_at].clone();
    let key = e.notes[note].key.clone();
    let written = "abababab-0000-0000-0000-000000000001";
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let own = read_strokes(&ink).unwrap().len();
    let mut content = e.acc.content(&first.id).unwrap();
    content["cPages"] = serde_json::json!({"pages": [{"id": written, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}}], "uuids": [{"first": "aaaaaaaa-0000-0000-0000-00000000000a", "second": 1}]});
    e.acc.put_files(&first.id, &[(format!("{}/{written}.rm", first.id), ink.clone()), (format!("{}.content", first.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    assert!(e.read_text(note).await.unwrap().contains("Page 1\n![[reMarkable/Ink/Notes/Pages/PDF.pdf#page=1]]"), "{:?}", e.log);

    // Edit as notebook: the text page, then one page for the PDF page that was written on
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    let nb = e.acc.list().unwrap().docs[doc_at].clone();
    let pages: Vec<String> = super::account::pdf_pages(&e.acc.content(&nb.id).unwrap()).into_iter().map(|p| p.0).collect();
    let from_pdf = e.notes[note].from_pdf.clone();
    assert!(nb.file_type == "notebook" && pages.len() == 2 && from_pdf.len() == 1 && from_pdf.get(&pages[1]) == Some(&1), "{pages:?} {from_pdf:?} {:?}", e.log);
    let added_file = format!("{}/{}.rm", nb.id, pages[1]);
    let added = e.acc.files(&nb.id).unwrap()[&added_file].clone();
    let on_it = read_strokes(&added).unwrap();
    assert!(on_it.len() == own && on_it.iter().all(|s| s.layer == "From the PDF, page 1"));
    assert!(e.log.iter().any(|l| l.contains("what you wrote on the PDF is on 1 page(s) after the text")) && e.notes.kept(&key, "pdf").is_some(), "{:?}", e.log);
    // the note and its notebook stay in step with the added page there, and the note shows the page once
    for _ in 0..3 {
        e.run_once().await.unwrap();
    }
    let text = e.read_text(note).await.unwrap();
    assert!(e.read_note(note).await.unwrap() == "Pages" && text.contains("Page 2\n![[reMarkable/Ink/Notes/Pages/Notebook page 02.svg]]") && !text.contains("PDF.pdf") && !e.exists("reMarkable/Ink/Notes/Pages/PDF.pdf"), "{text} {:?}", e.log);
    assert!(e.notes[note].from_pdf == from_pdf && e.acc.files(&nb.id).unwrap()[&added_file] == added && !e.log.iter().any(|l| l.contains("ERROR")), "{:?}", e.log);

    // one stroke erased on the added page: Back to PDF puts the rest onto the PDF's page, and the PDF has the
    // note's pages only
    let author = uuid::Uuid::parse_str(e.notes[note].author.as_deref().unwrap()).unwrap();
    let erased = write_strokes(&added, "From the PDF, page 1", &on_it[1..], author).unwrap();
    e.acc.put_files(&nb.id, &[(added_file.clone(), erased)]).unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note(note, "toggle").await.unwrap().0, "pdf");
    let second = e.acc.list().unwrap().docs[doc_at].clone();
    let files = e.acc.files(&second.id).unwrap();
    let content = e.acc.content(&second.id).unwrap();
    assert!(second.file_type == "pdf" && content["pageCount"] == 1 && e.notes[note].from_pdf.is_empty(), "{content} {:?}", e.log);
    assert_eq!(read_strokes(&files[&format!("{}/{written}.rm", second.id)]).unwrap().len(), own - 1, "{:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("what you changed on 1 page(s) of the PDF's handwriting goes back onto the PDF")), "{:?}", e.log);
    // the PDF as it was before the change is still kept, whole
    let earlier: Vec<String> = e.notes.kept_list(&key).into_iter().map(|k| k.0).filter(|n| n.starts_with("pdf-")).collect();
    assert!(earlier.iter().any(|name| {
        let mut zr = zip::ZipArchive::new(std::io::Cursor::new(e.kept_file(note, name).unwrap().1)).unwrap();
        let mut raw = Vec::new();
        zr.by_name(&format!("{}/{written}.rm", first.id)).is_ok_and(|mut f| std::io::Read::read_to_end(&mut f, &mut raw).is_ok()) && raw == ink
    }), "{earlier:?}");
    // the notebook held nothing of its own, so none is kept: its added page is not handwriting of the notebook
    assert!(e.notes.kept(&key, "notebook").is_none() && e.notes[note].shelf.is_none(), "{:?}", e.log);
    e.run_once().await.unwrap();
    // and the note shows the handwriting once, as the PDF's
    let text = e.read_text(note).await.unwrap();
    assert!(text.contains("Page 1\n![[reMarkable/Ink/Notes/Pages/PDF.pdf#page=1]]") && !text.contains("Notebook") && !e.exists("reMarkable/Ink/Notes/Pages/Notebook page 02.svg"), "{text} {:?}", e.log);

    // there and back again with nothing touched: the PDF page's file is left as it is
    let before = files[&format!("{}/{written}.rm", second.id)].clone();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    let nb = e.acc.list().unwrap().docs[doc_at].clone();
    let pages: Vec<String> = super::account::pdf_pages(&e.acc.content(&nb.id).unwrap()).into_iter().map(|p| p.0).collect();
    assert!(pages.len() == 2 && read_strokes(&e.acc.files(&nb.id).unwrap()[&format!("{}/{}.rm", nb.id, pages[1])]).unwrap().len() == own - 1, "{:?}", e.log);
    e.run_once().await.unwrap();
    let said = e.log.iter().filter(|l| l.contains("what you changed on")).count();
    assert_eq!(e.switch_note(note, "toggle").await.unwrap().0, "pdf");
    let third = e.acc.list().unwrap().docs[doc_at].clone();
    assert!(e.acc.files(&third.id).unwrap()[&format!("{}/{written}.rm", third.id)] == before && e.log.iter().filter(|l| l.contains("what you changed on")).count() == said, "{:?}", e.log);
}

/// Handwriting stays on its page of the PDF when the note is edited. When the page holds mostly other words by
/// then, the note's section says so beside the page.
#[tokio::test]
async fn a_page_whose_text_changed_a_lot_is_marked() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "erin";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();

    let (note, doc_at) = ("Notes/Moved.md", "Obsidian/Notes/Moved");
    e.vault.write(note, b"Pack the bags, book the train and call the hotel before Friday.", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let first = e.acc.list().unwrap().docs[doc_at].clone();
    let written = "cdcdcdcd-0000-0000-0000-000000000001";
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut content = e.acc.content(&first.id).unwrap();
    content["cPages"] = serde_json::json!({"pages": [{"id": written, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}}]});
    e.acc.put_files(&first.id, &[(format!("{}/{written}.rm", first.id), ink), (format!("{}.content", first.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    let page = "Page 1\n![[reMarkable/Ink/Notes/Moved/PDF.pdf#page=1]]";
    const SAYS: &str = "Page 1 (the note's text on this page has changed a lot since you wrote on it)\n![[reMarkable/Ink/Notes/Moved/PDF.pdf#page=1]]";
    assert!(e.read_text(note).await.unwrap().contains(page), "{:?}", e.log);

    // a few words changed: the handwriting is on the new PDF's page, and nothing is said
    let text = e.read_text(note).await.unwrap();
    e.vault.write(note, text.replace("before Friday", "before next Friday").as_bytes(), OLD).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let second = e.acc.list().unwrap().docs[doc_at].clone();
    let text = e.read_text(note).await.unwrap();
    assert!(second.id != first.id && e.acc.files(&second.id).unwrap().contains_key(&format!("{}/{written}.rm", second.id)) && text.contains(page) && !text.contains("changed a lot"), "{text} {:?}", e.log);

    // the page's text replaced: the handwriting is still on the page, and the note says what it sits over is other text
    let section = text[text.find("%% reMarkable handwriting").unwrap()..].to_string();
    e.vault.write(note, format!("Minutes of the yearly meeting: budget, elections and a new roof for the club house.\n\n{section}").as_bytes(), OLD).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let third = e.acc.list().unwrap().docs[doc_at].clone();
    let text = e.read_text(note).await.unwrap();
    assert!(third.id != second.id && e.acc.files(&third.id).unwrap().contains_key(&format!("{}/{written}.rm", third.id)) && text.contains(SAYS), "{text} {:?}", e.log);
    assert!(e.read_note(note).await.unwrap().starts_with("Minutes of the yearly meeting"));
    // it stays said through further passes and a further small edit, and the note's own text is not touched by it
    e.vault.write(note, text.replace("a new roof", "a new red roof").as_bytes(), OLD).await.unwrap();
    for _ in 0..3 {
        e.run_once().await.unwrap();
    }
    let text = e.read_text(note).await.unwrap();
    assert!(text.contains(SAYS) && text.matches("changed a lot").count() == 1 && e.read_note(note).await.unwrap().contains("a new red roof") && !e.log.iter().any(|l| l.contains("ERROR")), "{text} {:?}", e.log);

    // the text as it was when the page was written on: nothing is said any more
    e.vault.write(note, format!("Pack the bags, book the train and call the hotel before Friday.\n\n{}", &text[text.find("%% reMarkable handwriting").unwrap()..]).as_bytes(), OLD).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let text = e.read_text(note).await.unwrap();
    assert!(text.contains(page) && !text.contains("changed a lot"), "{text} {:?}", e.log);
}

/// Of the earlier PDFs kept with a note, the ones with something of their own stay, and the ones whose every page
/// file is on the PDF that followed are dropped: at a new PDF, and once for what was kept before.
#[tokio::test]
async fn only_earlier_pdfs_with_something_of_their_own_are_kept() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "grace";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();

    let (note, doc_at) = ("Notes/Kept.md", "Obsidian/Notes/Kept");
    e.vault.write(note, b"Kept", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert!(e.state.earlier_sorted, "a new installation has nothing from before to go through");
    let first = e.acc.list().unwrap().docs[doc_at].clone();
    let key = e.notes[note].key.clone();
    let written = "efefefef-0000-0000-0000-000000000001";
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let mut content = e.acc.content(&first.id).unwrap();
    content["cPages"] = serde_json::json!({"pages": [{"id": written, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}}]});
    e.acc.put_files(&first.id, &[(format!("{}/{written}.rm", first.id), ink.clone()), (format!("{}.content", first.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    let earlier = |e: &Engine| e.notes.kept_list(&key).into_iter().map(|k| k.0).collect::<Vec<_>>();

    // the note changes: the handwriting is on the new PDF byte for byte, so the PDF before it is not kept
    e.vault.write(note, e.read_text(note).await.unwrap().replace("Kept", "Kept, and edited").as_bytes(), OLD).await.unwrap();
    e.run_once().await.unwrap();
    let second = e.acc.list().unwrap().docs[doc_at].clone();
    assert!(second.id != first.id && e.acc.files(&second.id).unwrap().get(&format!("{}/{written}.rm", second.id)) == Some(&ink), "{:?}", e.log);
    assert!(earlier(&e).is_empty() && e.log.iter().any(|l| l.contains("Versions: Notes/Kept.md: 1 earlier PDF(s) are no longer kept")), "{:?} {:?}", earlier(&e), e.log);
    e.run_once().await.unwrap();

    // what an installation kept before: three earlier PDFs, oldest first. One whose page differs from what
    // followed, one that cannot be read, and one that is the PDF on the reMarkable page for page.
    let rmdoc = |page: &[u8]| {
        use std::io::Write;
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zw = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in [("old.content".to_string(), b"{}".as_slice()), ("old.pdf".to_string(), b"%PDF".as_slice()), (format!("old/{written}.rm"), page)] {
            zw.start_file(name, opts).unwrap();
            zw.write_all(data).unwrap();
        }
        zw.finish().unwrap();
        out.into_inner()
    };
    let own = b"strokes that are on no later PDF".to_vec();
    for kept in [rmdoc(&own), b"not a zip".to_vec(), rmdoc(&ink)] {
        e.notes.keep(&key, "pdf", &kept).unwrap();
        e.notes.set_aside(&key, "pdf").unwrap();
    }
    let before = earlier(&e);
    assert!(before.len() == 3 && before.iter().all(|n| n.starts_with("pdf-")), "{before:?}");
    // nothing is gone through a second time on its own
    e.run_once().await.unwrap();
    assert_eq!(earlier(&e), before);
    // the one pass over what was kept before: the copy of what is on the reMarkable goes, the others stay whole
    e.state.earlier_sorted = false;
    e.run_once().await.unwrap();
    let after = earlier(&e);
    assert!(e.state.earlier_sorted && after == before[..2], "{after:?} of {before:?} {:?}", e.log);
    let unique = e.kept_file(note, &after[0]).unwrap().1;
    assert_eq!(crate::notes::page_files(&unique).unwrap().get(&format!("{written}.rm")), Some(&own));
    assert_eq!(e.kept_file(note, &after[1]).unwrap().1, b"not a zip");
    // and they stay through further PDFs of the note
    e.vault.write(note, e.read_text(note).await.unwrap().replace("and edited", "and edited again").as_bytes(), OLD).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let third = e.acc.list().unwrap().docs[doc_at].clone();
    assert!(third.id != second.id && earlier(&e) == after && e.acc.files(&third.id).unwrap().get(&format!("{}/{written}.rm", third.id)) == Some(&ink) && !e.log.iter().any(|l| l.contains("ERROR")), "{:?} {:?}", earlier(&e), e.log);

    // a page erased on the reMarkable since: the PDF before holds what the new one does not, and stays
    e.acc.change_files(&third.id, &[], &[format!("{}/{written}.rm", third.id)]).unwrap();
    let rm_page = "efefefef-0000-0000-0000-000000000002";
    let mut content = e.acc.content(&third.id).unwrap();
    content["cPages"]["pages"][0]["id"] = rm_page.into();
    e.acc.put_files(&third.id, &[(format!("{}/{rm_page}.rm", third.id), ink.clone()), (format!("{}.content", third.id), content.to_string().into_bytes())]).unwrap();
    e.notes.keep(&key, "pdf", &rmdoc(&ink)).unwrap();
    e.notes.set_aside(&key, "pdf").unwrap();
    e.state.earlier_sorted = false;
    e.run_once().await.unwrap();
    assert_eq!(earlier(&e).len(), 3, "its page file is under a page the PDF on the reMarkable does not have: {:?}", e.log);
}

#[tokio::test]
async fn what_the_tablet_emails_to_the_vault_lands_in_the_inbox() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "inbox";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();

    let pdf = b"%PDF-1.4 the tablet's own".to_vec();
    let first = e.save_to_inbox(&[("Week: plan.pdf".into(), pdf.clone()), ("page 1.png".into(), b"png".to_vec())]).await.unwrap();
    assert_eq!(first, ["Inbox/reMarkable/Week- plan.pdf", "Inbox/reMarkable/page 1.png"]);
    // the same name again is a new file beside it, nothing is written over; a path in the name is not followed
    let again = e.save_to_inbox(&[("Week: plan.pdf".into(), b"%PDF-1.4 newer".to_vec()), ("../../.obsidian/x.json".into(), b"{}".to_vec())]).await.unwrap();
    assert_eq!(again, ["Inbox/reMarkable/Week- plan 2.pdf", "Inbox/reMarkable/x.json"]);
    assert_eq!(e.read("Inbox/reMarkable/Week- plan.pdf").await.unwrap(), pdf);
    // and it is in the vault itself, not only in what this engine knows
    let found = e.vault.find("Inbox/reMarkable/Week- plan 2.pdf").await.unwrap().unwrap();
    assert_eq!(e.vault.read(&found).await.unwrap(), b"%PDF-1.4 newer");

    // one image stays one image; a single-page send took the name before
    let one = e.save_sent_to_inbox(&[("Untitled - page 1.png".into(), b"one".to_vec())]).await.unwrap();
    assert_eq!(one, ["Inbox/reMarkable/Untitled - page 1.png"]);
    // the pages of a notebook in one email are one note that shows them in order, the images in the one attachments
    // folder of the inbox
    let pages: Vec<(String, Vec<u8>)> = vec![("Untitled - page 1.png".into(), b"p1".to_vec()), ("Untitled - page 2.png".into(), b"p2".to_vec()), ("Week.pdf".into(), b"%PDF-1.4 x".to_vec())];
    let sent = e.save_sent_to_inbox(&pages).await.unwrap();
    let at = "Inbox/reMarkable/attachments";
    assert_eq!(sent, ["Inbox/reMarkable/Untitled.md".to_string(), format!("{at}/Untitled page 1.png"), format!("{at}/Untitled page 2.png"), "Inbox/reMarkable/Week.pdf".into()]);
    assert_eq!(e.read_text("Inbox/reMarkable/Untitled.md").await.unwrap(), format!("![[{at}/Untitled page 1.png]]\n\n![[{at}/Untitled page 2.png]]\n"));
    assert_eq!(e.read(&format!("{at}/Untitled page 2.png")).await.unwrap(), b"p2");
    // the same notebook again: one number after the name of the note and of all its pages
    let again = e.save_sent_to_inbox(&pages[..2]).await.unwrap();
    assert_eq!(again, ["Inbox/reMarkable/Untitled 2.md".to_string(), format!("{at}/Untitled 2 page 1.png"), format!("{at}/Untitled 2 page 2.png")]);
    // a page image alone takes the name too, and a path in the name is not followed
    e.write(&format!("{at}/Trip page 2.png"), b"x").await.unwrap();
    let trip = e.save_sent_to_inbox(&[("../../Trip - page 1.png".into(), b"a".to_vec()), ("../../Trip - page 2.png".into(), b"b".to_vec())]).await.unwrap();
    assert_eq!(trip, ["Inbox/reMarkable/Trip 2.md".to_string(), format!("{at}/Trip 2 page 1.png"), format!("{at}/Trip 2 page 2.png")]);
    // the attachments folder is not offered to the reMarkable's Import files; the notes are
    let inbox: Vec<String> = e.tablet_listing("Inbox/reMarkable").unwrap().into_iter().map(|x| x.0).collect();
    assert!(!inbox.contains(&"attachments".to_string()) && inbox.contains(&"Untitled.md".to_string()), "{inbox:?}");
    assert!(e.tablet_listing(at).is_err() && e.tablet_read(&format!("{at}/Untitled page 1.png")).await.is_err());

}

#[tokio::test]
async fn the_home_cloud_panel_reads_the_status_and_pauses_the_sync() {
    use serde_json::{json, Value};
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url, couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = crate::config::Config::for_tests();
    cfg.data_dir = dir.path().to_path_buf();
    let app = crate::api::App::new(Arc::new(cfg)).unwrap();
    let uid = "panel";
    app.st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    app.st.create_empty_root(uid).unwrap();
    let token = "t".repeat(40);
    app.obsidian.save_config(uid, &super::Config { link, token_sha256: super::sha256(&token), heartbeat: String::new() }).unwrap();
    app.obsidian.launch(uid);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = crate::api::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let http = reqwest::Client::new();
    let get = |path: &'static str, token: Option<String>| {
        let (http, base) = (http.clone(), base.clone());
        async move {
            let mut rq = http.get(format!("{base}{path}"));
            if let Some(t) = token {
                rq = rq.bearer_auth(t);
            }
            let r = rq.send().await.unwrap();
            if r.status() == 200 {
                assert_eq!(r.headers()["cache-control"], "no-store");
            }
            (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
        }
    };
    let pause = |to: bool, token: String| {
        let (http, base) = (http.clone(), base.clone());
        async move {
            let r = http.post(format!("{base}/obsidian/api/pause")).bearer_auth(token).json(&json!({"paused": to})).send().await.unwrap();
            (r.status().as_u16(), r.json::<Value>().await.unwrap_or(Value::Null))
        }
    };

    // anyone: that it answers, its version and the commit it was built from when the build said, nothing of an account
    let (code, v) = get("/api/v1/status", None).await;
    assert_eq!(code, 200);
    let mut public = json!({"ok": true, "version": env!("CARGO_PKG_VERSION")});
    if let Some(rev) = crate::api::REVISION.filter(|r| !r.is_empty()) {
        public["revision"] = rev.into();
    }
    assert_eq!(v, public);
    // a token that is refused says so
    assert_eq!(get("/api/v1/status", Some("x".repeat(40))).await.0, 401);
    assert_eq!(pause(true, "x".repeat(40)).await.0, 401);
    // with the menu's token: the pause state, from either address
    let mut opened = false;
    for _ in 0..100 {
        if app.obsidian.runner(uid).is_some_and(|r| r.engine.try_lock().is_ok_and(|g| g.is_some())) {
            opened = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(opened, "the vault opens");
    let (code, v) = get("/obsidian/api/status", Some(token.clone())).await;
    assert_eq!((code, &v["paused"]), (200, &json!(false)), "{v}");
    // and how the sync stands: once a pass has finished, connected, how long ago, and the database's generation
    let r = app.obsidian.runner(uid).unwrap();
    for _ in 0..100 {
        if r.last_ok.lock().is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let (_, v) = get("/api/v1/status", Some(token.clone())).await;
    let l = &v["livesync"];
    assert!(l["state"] == "connected" && l["lastSyncAgo"].as_u64().is_some_and(|s| s < 60) && l["generation"] == 12, "{v}");
    let (code, v) = pause(true, token.clone()).await;
    assert_eq!((code, &v), (200, &json!({"ok": true, "paused": true})), "{v}");
    assert_eq!(get("/api/v1/status", Some(token.clone())).await.1["paused"], json!(true));
    // the same setting as the web ui's "Pause everything", kept in the vault's settings
    assert!(r.engine.lock().await.as_ref().unwrap().settings.paused);
    let (code, v) = pause(false, token.clone()).await;
    assert_eq!((code, &v["paused"]), (200, &json!(false)), "{v}");
    assert_eq!(get("/api/v1/status", Some(token.clone())).await.1["paused"], json!(false));
    // what became of a switch the menu asked for: by the request its answer carried, with the token only
    r.outcome("abc123", "some-id", "pdf", "failed", "the reason".into());
    let (code, v) = get("/obsidian/api/switch/abc123", Some(token.clone())).await;
    assert_eq!((code, &v["state"], &v["message"], &v["ok"]), (200, &json!("failed"), &json!("the reason"), &json!(false)), "{v}");
    assert_eq!(get("/obsidian/api/switch/nope00", Some(token)).await.0, 404);
    assert_eq!(get("/obsidian/api/switch/abc123", None).await.0, 401);
    app.obsidian.stop(uid);
}

#[tokio::test]
async fn the_vault_is_import_files_storage_and_hides_what_is_its_own() {
    use crate::integrations::{decode_name, storage_provider, Download, OBSIDIAN_FILES, ROOT_FOLDER};
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    // end-to-end encrypted, with the file names hidden in the database
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "reader";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    {
        let e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link.clone(), dir.path().join("setup-state.json")).await.unwrap();
        for (path, data) in [("Books/Guide.pdf", &b"%PDF guide"[..]), (".obsidian/app.json", b"{}"), (".trash/Old.pdf", b"%PDF old"), ("Notes/Plan.md", b"# Plan"), ("Top.pdf", b"%PDF top"), ("Inbox/reMarkable/Scan.pdf", b"%PDF scan")] {
            e.vault.write(path, data, OLD).await.unwrap();
        }
    }

    // a key that is not the vault's: a clear refusal, never the sealed names
    let wrong = Link { passphrase: "not-the-pass".into(), ..link.clone() };
    let res = match Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, wrong, dir.path().join("wrong-state.json")).await {
        Ok(mut e) => e.refresh_index().await.map(|_| e.tablet_listing("").unwrap_or_default()),
        Err(x) => Err(x),
    };
    let message = format!("{:#}", res.map(|l| l.len()).expect_err("a wrong passphrase cannot read the vault"));
    assert!(message.contains("wrong passphrase") && !message.contains(super::livesync::PREFIX_META), "{message}");

    let m = super::Manager::new(st.clone(), crate::hub::Hub::new(), Arc::new(crate::db::Db::memory()));
    m.save_config(uid, &super::Config { link, token_sha256: String::new(), heartbeat: String::new() }).unwrap();
    m.launch(uid);
    let mut u = st.get_user(uid).unwrap();
    u.integrations.push(crate::user::IntegrationConfig { id: "vault".into(), provider: OBSIDIAN_FILES.into(), name: "Obsidian".into(), ..Default::default() });
    let p = storage_provider(&u, "vault", &m).unwrap();
    // the runner opens the vault in the background
    let mut top = None;
    for _ in 0..100 {
        if let Ok(f) = p.list(ROOT_FOLDER, 2).await {
            top = Some(f);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let top = top.expect("the vault is listed");
    assert_eq!(top.name, "Obsidian");
    let folders: Vec<&str> = top.sub_folders.iter().map(|f| f.name.as_str()).collect();
    // the vault's own folders are hidden, the names are plain ("reMarkable" is the engine's, made by its first pass)
    assert!(["Books", "Inbox", "Notes"].iter().all(|f| folders.contains(f)), "{folders:?}");
    assert!(folders.iter().all(|f| !f.starts_with('.') && !f.starts_with(super::livesync::PREFIX_META)), "{folders:?}");
    assert_eq!(top.files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["Top"]);
    let books = top.sub_folders.iter().find(|f| f.name == "Books").unwrap();
    let guide = books.files.iter().find(|f| f.name == "Guide").expect("a level deeper");
    match p.download(&guide.file_id).await.unwrap() {
        Download::Bytes(b) => assert_eq!(b, b"%PDF guide"),
        _ => panic!("the vault gives bytes"),
    }
    // nothing hidden or outside the vault can be opened or listed
    for path in ["/.obsidian/app.json", "/.trash/Old.pdf", "/../Top.pdf/../../etc/passwd", "/Books/Missing.pdf"] {
        assert!(p.download(&crate::integrations::encode_name(path)).await.is_err(), "{path}");
    }
    assert!(p.list(&crate::integrations::encode_name("/.obsidian"), 1).await.is_err());
    // a save from the reMarkable goes to the inbox beside a file of the same name, never over it
    let id = p.upload(&crate::integrations::encode_name("/Books"), "Scan", "pdf", b"%PDF new".to_vec()).await.unwrap();
    assert_eq!(decode_name(&id).unwrap(), "/Inbox/reMarkable/Scan 2.pdf");
    let reread = |path: &'static str| {
        let (m, uid) = (m.clone(), uid.to_string());
        async move { m.vault_read(&uid, path).await.unwrap() }
    };
    assert_eq!(reread("Inbox/reMarkable/Scan.pdf").await, b"%PDF scan");
    assert_eq!(reread("Inbox/reMarkable/Scan 2.pdf").await, b"%PDF new");
    m.stop(uid);
}

/// Any PDF or notebook switches both ways from the reMarkable's menu, as sent notes do, and nothing is lost: the
/// notebook holds each PDF page's text as typed text and its handwriting, Back to PDF brings the original PDF back
/// with the old and the new handwriting, and the next Edit as notebook brings the same notebook back.
#[tokio::test]
async fn any_pdf_or_notebook_switches_both_ways_losing_nothing() {
    use rmapi::ink::{read_strokes, write_strokes, Frame};
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "erin";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    let a = uuid::Uuid::parse_str("aaaaaaaa-0000-4000-8000-00000000000a").unwrap();

    // a PDF of three pages: text, a scan without text, and a page turned a quarter, written on twice
    let pdf = super::anydoc::test_pdf(&[("First page text\n# Not a heading", 0), ("", 0), ("Turned page", 90)]);
    e.listing = e.acc.list().unwrap();
    let id = e.acc.put_pdf(&mut e.listing, "Books", "Paper", &pdf).unwrap();
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let own = read_strokes(&ink).unwrap();
    // one stroke near the right edge of the turned page as it is shown: 842 points wide
    let turned = Frame::pdf_page(842.0, 595.0);
    let mut edge = own[0].clone();
    for p in edge.points.iter_mut() {
        p.x = (turned.x + turned.w * 0.95) as f32;
        p.y = (turned.h * 0.5) as f32;
    }
    let edge_page = write_strokes(&rmapi::ink::blank_page(1404, 1872, a), "Layer 1", std::slice::from_ref(&edge), a).unwrap();
    let pids = ["c0000000-0000-4000-8000-000000000000", "c0000000-0000-4000-8000-000000000001", "c0000000-0000-4000-8000-000000000002"];
    let mut content = e.acc.content(&id).unwrap();
    content["cPages"] = serde_json::json!({"pages": pids.iter().enumerate().map(|(i, p)| serde_json::json!({"id": p, "idx": {"timestamp": "1:2", "value": format!("b{}", (b'a' + i as u8) as char)}, "redir": {"timestamp": "1:1", "value": i}})).collect::<Vec<_>>(), "uuids": [{"first": a.to_string(), "second": 1}]});
    content.as_object_mut().unwrap().remove("pages");
    e.acc.put_files(&id, &[(format!("{id}/{}.rm", pids[0]), ink.clone()), (format!("{id}/{}.rm", pids[2]), edge_page.clone()), (format!("{id}.content"), content.to_string().into_bytes())]).unwrap();
    e.listing = e.acc.list().unwrap();

    // Edit as notebook: a page for each PDF page, its text typed, its handwriting in a layer named after it
    let (mode, _, changed) = e.switch_document(&id, "notebook").await.unwrap().unwrap();
    assert!(mode == "notebook" && changed, "{:?}", e.log);
    let nb = e.listing.docs["Books/Paper"].clone();
    assert_eq!(nb.file_type, "notebook");
    let pages: Vec<String> = super::account::pdf_pages(&e.acc.content(&nb.id).unwrap()).into_iter().map(|p| p.0).collect();
    let files = e.acc.files(&nb.id).unwrap();
    let page = |n: usize| files[&format!("{}/{}.rm", nb.id, pages[n])].clone();
    assert_eq!(pages.len(), 3);
    let texts: Vec<String> = (0..3).map(|n| rmtext::page_text(&page(n)).unwrap().0).collect();
    assert!(texts[0].contains("First page text") && texts[0].contains("Not a heading") && !texts[0].contains("# Not") && texts[1].trim().is_empty() && texts[2].contains("Turned page"), "{texts:?}");
    let on_first = read_strokes(&page(0)).unwrap();
    assert!(on_first.len() == own.len() && on_first.iter().all(|s| s.layer == "From the PDF, page 1"));
    assert!(read_strokes(&page(1)).unwrap().is_empty());
    // the turned page's stroke is near the right edge of the notebook page, not past it
    let paper = Frame::of_page(&page(2));
    let x = read_strokes(&page(2)).unwrap()[0].points[0].x as f64;
    assert!(x > paper.x + paper.w * 0.85 && x < paper.x + paper.w, "{x} on {paper:?}");
    let key = e.state.switched.keys().next().unwrap().clone();
    assert!(e.state.switched[&key].id == nb.id && e.switched_kept(&key, "pdf").is_some() && !e.listing.has_id(&id), "{:?}", e.state.switched);
    assert!(e.log.iter().any(|l| l.contains("1 page(s) have no text to read")), "{:?}", e.log);
    // a reMarkable that has not synced since taps the PDF again: nothing more changes
    assert!(!e.switch_document(&id, "notebook").await.unwrap().unwrap().2);

    // in the notebook: a stroke erased on the first page, one drawn on the scan's page
    let erased = write_strokes(&page(0), "From the PDF, page 1", &on_first[1..], a).unwrap();
    let mut drawn = own[0].clone();
    drawn.layer = "Layer 1".into();
    let on_scan = write_strokes(&page(1), "Layer 1", std::slice::from_ref(&drawn), a).unwrap();
    e.acc.put_files(&nb.id, &[(format!("{}/{}.rm", nb.id, pages[0]), erased), (format!("{}/{}.rm", nb.id, pages[1]), on_scan)]).unwrap();

    // Back to PDF: the original PDF, its pages with the old and the new handwriting
    let (mode, _, changed) = e.switch_document(&nb.id, "pdf").await.unwrap().unwrap();
    assert!(mode == "pdf" && changed, "{:?}", e.log);
    let back = e.listing.docs["Books/Paper"].clone();
    let pfiles = e.acc.files(&back.id).unwrap();
    assert!(back.file_type == "pdf" && pfiles[&format!("{}.pdf", back.id)] == pdf, "the PDF is the original");
    let ids: Vec<String> = super::account::pdf_pages(&e.acc.content(&back.id).unwrap()).into_iter().map(|p| p.0).collect();
    let pdf_page = |n: usize| pfiles.get(&format!("{}/{}.rm", back.id, ids[n])).cloned();
    assert_eq!(read_strokes(&pdf_page(0).unwrap()).unwrap().len(), own.len() - 1);
    assert_eq!(read_strokes(&pdf_page(1).unwrap()).unwrap().len(), 1);
    assert_eq!(pdf_page(2).unwrap(), edge_page, "a page nothing was changed on keeps its own file");
    let after_first = (pdf_page(0).unwrap(), pdf_page(1).unwrap());
    // the notebook is kept, without the strokes that went onto the PDF
    assert!(e.switched_kept(&key, "notebook").is_some() && e.switched_kept(&key, "pdf").is_none() && !e.listing.has_id(&nb.id));

    // twice more there and back: the same notebook with its text and everything written, then the same PDF
    for _ in 0..2 {
        assert_eq!(e.switch_document(&e.listing.docs["Books/Paper"].id.clone(), "notebook").await.unwrap().unwrap().0, "notebook");
        let nb = e.listing.docs["Books/Paper"].clone();
        let order: Vec<String> = super::account::pdf_pages(&e.acc.content(&nb.id).unwrap()).into_iter().map(|p| p.0).collect();
        let files = e.acc.files(&nb.id).unwrap();
        let counts: Vec<usize> = order.iter().map(|p| read_strokes(&files[&format!("{}/{p}.rm", nb.id)]).unwrap().len()).collect();
        assert_eq!(counts, vec![own.len() - 1, 1, 1], "{:?}", e.log);
        assert!(rmtext::page_text(&files[&format!("{}/{}.rm", nb.id, order[0])]).unwrap().0.contains("First page text"));
        assert_eq!(e.switch_document(&nb.id, "pdf").await.unwrap().unwrap().0, "pdf");
        let back = e.listing.docs["Books/Paper"].clone();
        let pfiles = e.acc.files(&back.id).unwrap();
        let ids: Vec<String> = super::account::pdf_pages(&e.acc.content(&back.id).unwrap()).into_iter().map(|p| p.0).collect();
        let now: Vec<Vec<u8>> = ids.iter().map(|p| pfiles[&format!("{}/{p}.rm", back.id)].clone()).collect();
        assert!(now[0] == after_first.0 && now[1] == after_first.1 && now[2] == edge_page, "nothing touched, nothing rewritten: {:?}", e.log);
    }
    assert!(!e.log.iter().any(|l| l.contains("ERROR")), "{:?}", e.log);
}

/// A PDF locked with a password, or one that cannot be read, is refused with the reason, and nothing changes. A
/// notebook made on the reMarkable becomes a PDF with its handwriting as strokes, and comes back.
#[tokio::test]
async fn a_locked_pdf_is_refused_and_a_notebook_of_the_remarkable_s_becomes_a_pdf() {
    use rmapi::ink::read_strokes;
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "finn";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();

    let mut doc = lopdf::Document::load_mem(&super::anydoc::test_pdf(&[("Secret", 0)])).unwrap();
    doc.trailer.set("ID", vec![lopdf::Object::string_literal("0123456789abcdef"), lopdf::Object::string_literal("0123456789abcdef")]);
    let state = lopdf::EncryptionState::try_from(lopdf::EncryptionVersion::V2 { document: &doc, owner_password: "owner", user_password: "user", key_length: 128, permissions: lopdf::Permissions::all() }).unwrap();
    doc.encrypt(&state).unwrap();
    let mut locked = Vec::new();
    doc.save_to(&mut locked).unwrap();
    e.listing = e.acc.list().unwrap();
    let id = e.acc.put_pdf(&mut e.listing, "", "Locked", &locked).unwrap();
    let broken = e.acc.put_pdf(&mut e.listing, "", "Broken", b"%PDF-1.4 not a PDF at all").unwrap();
    e.listing = e.acc.list().unwrap();
    let before = e.acc.list().unwrap().docs.len();
    for (doc, why) in [(&id, "password"), (&broken, "cannot be read")] {
        let err = e.switch_document(doc, "notebook").await.unwrap_err().to_string();
        assert!(err.contains(why) && err.contains("nothing is changed"), "{err}");
    }
    let after = e.acc.list().unwrap();
    assert!(after.docs.len() == before && after.docs["Locked"].id == id && after.docs["Locked"].file_type == "pdf" && e.state.switched.is_empty());

    // a notebook written on the reMarkable
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let own = read_strokes(&ink).unwrap().len();
    let nid = "dddddddd-0000-4000-8000-000000000001";
    st.create_from_rmdoc(uid, "", &notebook_zip(nid, "Sketch", "", &ink), None).unwrap();
    e.listing = e.acc.list().unwrap();
    let nb = e.listing.docs["Sketch"].id.clone();
    assert_eq!(e.switch_document(&nb, "pdf").await.unwrap().unwrap().0, "pdf", "{:?}", e.log);
    let pdf = e.listing.docs["Sketch"].clone();
    let files = e.acc.files(&pdf.id).unwrap();
    let read = super::anydoc::read_pdf(&files[&format!("{}.pdf", pdf.id)], false).unwrap();
    let ids: Vec<String> = super::account::pdf_pages(&e.acc.content(&pdf.id).unwrap()).into_iter().map(|p| p.0).collect();
    assert!(pdf.file_type == "pdf" && read.sizes.len() == 1 && ids.len() == 1, "{:?}", e.log);
    assert_eq!(read_strokes(&files[&format!("{}/{}.rm", pdf.id, ids[0])]).unwrap().len(), own);
    // and back: the notebook as it was, its strokes back on its page
    assert_eq!(e.switch_document(&pdf.id, "notebook").await.unwrap().unwrap().0, "notebook");
    let again = e.listing.docs["Sketch"].clone();
    let content = e.acc.content(&again.id).unwrap();
    let pid = super::account::pdf_pages(&content)[0].0.clone();
    let page = e.acc.files(&again.id).unwrap()[&format!("{}/{pid}.rm", again.id)].clone();
    assert_eq!(read_strokes(&page).unwrap().len(), own);
    assert_eq!(content.pointer("/cPages/pages/0/template/value").and_then(|v| v.as_str()), Some("P Lines medium"), "the notebook keeps its template");
}

/// A notebook brought into the vault, made a PDF from the reMarkable's menu and back: its notes stay in the vault
/// all along, as an archived notebook's do, and nothing is removed.
#[tokio::test]
async fn a_notebook_in_the_vault_keeps_its_notes_while_it_is_a_pdf() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "gina";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let work = st.create_blob_folder(uid, "Work", "").unwrap();
    let nb_id = "44444444-0000-0000-0000-000000000004";
    let tablet = uuid::Uuid::parse_str("aaaaaaaa-0000-0000-0000-000000000000").unwrap();
    let page = rmtext::page_with_text("Plan for the week", &tablet).unwrap();
    st.create_from_rmdoc(uid, &work.id, &notebook_zip(nb_id, "Week", &work.id, &page), None).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"import": {"Work": true}}).to_string().as_bytes(), OLD).await.unwrap();
    e.run_once().await.unwrap();
    let cover = "reMarkable/Work/Week/Week.md";
    assert!(e.exists(cover) && e.notes.notebooks.contains_key(nb_id), "{:?}", e.log);

    e.listing = e.acc.list().unwrap();
    let (mode, _, changed) = e.switch_document(nb_id, "pdf").await.unwrap().unwrap();
    assert!(mode == "pdf" && changed && e.notes.notebooks[nb_id].archived, "{:?}", e.log);
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    assert!(e.exists(cover) && !e.log.iter().any(|l| l.contains("Removal:")), "{:?}", e.log);
    let as_pdf = e.acc.list().unwrap().docs["Work/Week"].id.clone();
    e.listing = e.acc.list().unwrap();
    assert_eq!(e.switch_document(&as_pdf, "notebook").await.unwrap().unwrap().0, "notebook");
    assert!(e.acc.list().unwrap().has_id(nb_id), "the notebook is back under its own id");
    e.run_once().await.unwrap();
    assert!(e.exists(cover) && !e.notes.notebooks[nb_id].archived && !e.log.iter().any(|l| l.contains("Removal:")), "{:?}", e.log);
}

/// Without the .pdf (or any page file): what a reMarkable sends of a document it holds only as a name, as it does for
/// one it offloaded to the cloud.
fn husk(rmdoc: &[u8]) -> Vec<u8> {
    use std::io::{Read, Write};
    let mut zr = zip::ZipArchive::new(std::io::Cursor::new(rmdoc)).unwrap();
    let mut out = std::io::Cursor::new(Vec::new());
    let mut z = zip::ZipWriter::new(&mut out);
    for i in 0..zr.len() {
        let mut f = zr.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        if name.ends_with(".metadata") || name.ends_with(".content") {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).unwrap();
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(&buf).unwrap();
        }
    }
    z.finish().unwrap();
    out.into_inner()
}

/// The reMarkable holds the form a switch replaced until it syncs, and may send it back: whole, or (offloaded) as
/// its name only. Either way the note has one document on the reMarkable, the new form, and nothing written is lost.
#[tokio::test]
async fn the_form_a_switch_replaced_coming_back_is_not_left_beside_the_new_one() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "erin";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();
    let (note, doc_at) = ("Notes/Back.md", "Obsidian/Notes/Back");
    e.vault.write(note, b"# Back\nSome text", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let same_name = |e: &Engine| -> Vec<(String, String, i64)> {
        let t = st.cached_tree(uid).unwrap();
        let _ = e;
        t.docs.iter().filter(|d| d.meta.document_name == "Back" && d.meta.parent != "trash").map(|d| (d.entry.entry_name.clone(), d.payload_type.clone(), d.display_size())).collect()
    };

    for husk_only in [false, true] {
        let pdf = e.acc.list().unwrap().docs[doc_at].clone();
        let parent = pdf.parent.clone();
        let rmdoc = st.export_rmdoc(uid, &pdf.id).unwrap();
        assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
        // the reMarkable, not yet synced, sends the PDF it still holds
        st.create_from_rmdoc(uid, &parent, &if husk_only { husk(&rmdoc) } else { rmdoc.clone() }, None).unwrap();
        let key = e.notes[note].key.clone();
        let earlier = |e: &Engine| e.notes.kept_list(&key).into_iter().filter(|k| k.0.starts_with("pdf-")).count();
        let before = earlier(&e);
        e.run_once().await.unwrap();
        e.run_once().await.unwrap();
        let docs = same_name(&e);
        assert_eq!(docs.len(), 1, "one document of the note's name: {docs:?} {:?}", e.log);
        assert_eq!(docs[0].1, "notebook", "husk {husk_only}: {docs:?} {:?}", e.log);
        assert!(e.log.iter().any(|l| l.contains("the reMarkable sent back the pdf it was switched from")), "{:?}", e.log);
        // what it held is kept with the note; a copy of its name only leaves nothing to keep
        assert_eq!(earlier(&e), before + usize::from(!husk_only), "{:?}", e.notes.kept_list(&key));
        // it is not taken for the note's copy, gone or moved, by the passes after
        assert!(!e.log.iter().any(|l| l.contains("ERROR") || l.contains("deleted on the reMarkable")), "{:?}", e.log);
        assert_eq!(e.switch_note(note, "pdf").await.unwrap().0, "pdf");
        e.run_once().await.unwrap();
        let docs = same_name(&e);
        assert!(docs.len() == 1 && docs[0].1 == "pdf", "{docs:?} {:?}", e.log);
    }

    // the same for any other PDF: Edit as notebook, then the PDF comes back from the reMarkable
    let pdf = super::anydoc::test_pdf(&[("A page", 0)]);
    e.listing = e.acc.list().unwrap();
    let id = e.acc.put_pdf(&mut e.listing, "Books", "Plain", &pdf).unwrap();
    let parent = e.listing.by_id[&id].parent.clone();
    let rmdoc = st.export_rmdoc(uid, &id).unwrap();
    assert_eq!(e.switch_document(&id, "notebook").await.unwrap().unwrap().0, "notebook");
    st.create_from_rmdoc(uid, &parent, &rmdoc, None).unwrap();
    e.run_once().await.unwrap();
    let plain: Vec<String> = st.cached_tree(uid).unwrap().docs.iter().filter(|d| d.meta.document_name == "Plain").map(|d| d.payload_type.clone()).collect();
    assert_eq!(plain, ["notebook"], "{:?}", e.log);
    // the tablet's own converter leaves this one to the server: both of its forms are named
    let now = e.state.switched.values().find(|s| s.taken.contains(&id)).map(|s| s.id.clone()).unwrap();
    let named = e.server_converted();
    assert!(named.contains(&id) && named.contains(&now) && !named.contains(&String::new()), "{named:?}");
    let key = e.state.switched.iter().find(|(_, s)| s.taken.contains(&id)).map(|(k, _)| k.clone()).unwrap();
    let kept: Vec<String> = std::fs::read_dir(st.user_path(uid).unwrap().join("switched").join(key)).unwrap().flatten().map(|f| f.file_name().to_string_lossy().to_string()).collect();
    assert!(kept.iter().any(|f| f.starts_with("pdf-")) && kept.contains(&"pdf.rmdoc".to_string()), "{kept:?}");
}

/// The menu asks for a switch before the reMarkable has sent what was just written or typed in the document. The
/// switch waits for its sync, so strokes written on a PDF just before Edit as notebook are in the notebook, and text
/// typed in a note's notebook just before Back to PDF is in the note.
#[tokio::test]
async fn a_switch_from_the_menu_waits_for_what_the_remarkable_had_not_sent() {
    use rmapi::ink::read_strokes;
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "fay";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let hub = crate::hub::Hub::new();
    let mut e = Engine::open(st.clone(), hub.clone(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    let r = super::Runner::new(uid);
    let hold = |r: &super::Runner, id: &str, to: &str| {
        r.held.lock().push(super::Held { id: id.into(), to: to.into(), at: std::time::Instant::now(), rid: "test".into() });
        r.switching.lock().insert(id.into());
    };

    // a PDF: Edit as notebook is asked for and held
    let pdf = super::anydoc::test_pdf(&[("A page", 0)]);
    e.listing = e.acc.list().unwrap();
    let id = e.acc.put_pdf(&mut e.listing, "Books", "Late ink", &pdf).unwrap();
    assert_eq!(e.switch_ahead(&id, "notebook").unwrap(), Some(("notebook".into(), true, "already a PDF".into())));
    hold(&r, &id, "notebook");
    // not due before the reMarkable syncs
    super::carry_out_held(&r, &hub, &mut e).await;
    assert_eq!(e.acc.list().unwrap().by_id[&id].file_type, "pdf", "{:?}", e.log);
    // the reMarkable sends the strokes written just before the tap, then says it synced
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let a = "aaaaaaaa-0000-4000-8000-00000000000a";
    let pid = "c0000000-0000-4000-8000-000000000000";
    let mut content = e.acc.content(&id).unwrap();
    content["cPages"] = serde_json::json!({"pages": [{"id": pid, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}}], "uuids": [{"first": a, "second": 1}]});
    content.as_object_mut().unwrap().remove("pages");
    e.acc.put_files(&id, &[(format!("{id}/{pid}.rm"), ink.clone()), (format!("{id}.content"), content.to_string().into_bytes())]).unwrap();
    *r.synced.lock() = Some(std::time::Instant::now());
    super::carry_out_held(&r, &hub, &mut e).await;
    let listing = e.acc.list().unwrap();
    let nb = listing.docs["Books/Late ink"].clone();
    assert_eq!(nb.file_type, "notebook", "{:?}", e.log);
    let files = e.acc.files(&nb.id).unwrap();
    let strokes: usize = files.iter().filter(|(n, _)| n.ends_with(".rm")).map(|(_, raw)| read_strokes(raw).map(|s| s.len()).unwrap_or(0)).sum();
    assert_eq!(strokes, read_strokes(&ink).unwrap().len(), "the strokes written just before the tap are in the notebook: {:?}", e.log);
    assert!(r.held.lock().is_empty() && !r.switching.lock().contains(&id));

    // a sent note as a notebook: Back to PDF is asked for, then the reMarkable sends what was typed
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();
    let note = "Notes/Typed.md";
    e.vault.write(note, b"First line", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    e.run_once().await.unwrap();
    let nb = e.acc.list().unwrap().docs["Obsidian/Notes/Typed"].clone();
    assert_eq!(e.switch_ahead(&nb.id, "pdf").unwrap().map(|x| (x.0, x.1)), Some(("pdf".into(), true)));
    hold(&r, &nb.id, "pdf");
    let files = e.acc.files(&nb.id).unwrap();
    let (name, raw) = files.iter().find(|(n, _)| n.ends_with(".rm")).map(|(n, r)| (n.clone(), r.clone())).unwrap();
    let mut f = rmtext::RmFile::parse(&raw).unwrap();
    let tablet = uuid::Uuid::parse_str(a).unwrap();
    rmtext::apply_text(&mut f, "First line\nTyped on the tablet", &tablet).unwrap();
    e.acc.put_files(&nb.id, &[(name, f.to_bytes())]).unwrap();
    *r.synced.lock() = Some(std::time::Instant::now());
    super::carry_out_held(&r, &hub, &mut e).await;
    assert_eq!(e.acc.list().unwrap().docs["Obsidian/Notes/Typed"].file_type, "pdf", "{:?}", e.log);
    assert!(e.read_note(note).await.unwrap().contains("Typed on the tablet"), "{:?}", e.log);

    // a reMarkable with nothing to send asks for the root hash and writes nothing: the switch waits only that long
    let late = e.acc.list().unwrap().docs["Books/Late ink"].clone();
    e.listing = e.acc.list().unwrap();
    assert_eq!(e.switch_ahead(&late.id, "pdf").unwrap().map(|x| (x.0, x.1)), Some(("pdf".into(), true)));
    hold(&r, &late.id, "pdf");
    hub.root_asked(uid, "tablet");
    super::carry_out_held(&r, &hub, &mut e).await;
    assert_eq!(e.acc.list().unwrap().docs["Books/Late ink"].file_type, "notebook", "not before the quiet time: {:?}", e.log);
    tokio::time::sleep(super::QUIET + std::time::Duration::from_millis(100)).await;
    super::carry_out_held(&r, &hub, &mut e).await;
    assert_eq!(e.acc.list().unwrap().docs["Books/Late ink"].file_type, "pdf", "{:?}", e.log);
    // the menu can ask what became of a held switch: done, or failed with the reason, as a late failure is shown
    let outcome = |r: &super::Runner, request: &str| r.outcomes.lock().iter().find(|o| o.request == request).map(|o| (o.state, o.message.clone()));
    assert_eq!(outcome(&r, "test").map(|o| o.0), Some("done"));
    r.held.lock().push(super::Held { id: "00000000-0000-4000-8000-00000000dead".into(), to: "pdf".into(), at: std::time::Instant::now(), rid: "menu gone01".into() });
    *r.synced.lock() = Some(std::time::Instant::now());
    super::carry_out_held(&r, &hub, &mut e).await;
    let (state, message) = outcome(&r, "gone01").unwrap();
    assert_eq!(state, "failed");
    assert!(message.contains("no longer"), "{message}");
}

/// Item 5 of the owner's test: in notebook form, ink drawn on the page added for the PDF's handwriting reaches the
/// note, typing afterwards keeps it, and Back to PDF brings it onto the PDF's page.
#[tokio::test]
async fn ink_on_the_page_added_for_the_pdf_reaches_the_note_and_the_pdf() {
    use rmapi::ink::{read_strokes, write_strokes};
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "gus";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();
    let (note, doc_at) = ("Notes/Second.md", "Obsidian/Notes/Second");
    e.vault.write(note, b"Second page test", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let first = e.acc.list().unwrap().docs[doc_at].clone();
    let written = "abababab-0000-0000-0000-000000000002";
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let own = read_strokes(&ink).unwrap();
    let mut content = e.acc.content(&first.id).unwrap();
    content["cPages"] = serde_json::json!({"pages": [{"id": written, "idx": {"timestamp": "1:2", "value": "ba"}, "redir": {"timestamp": "1:1", "value": 0}}], "uuids": [{"first": "aaaaaaaa-0000-0000-0000-00000000000a", "second": 1}]});
    e.acc.put_files(&first.id, &[(format!("{}/{written}.rm", first.id), ink.clone()), (format!("{}.content", first.id), content.to_string().into_bytes())]).unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    e.run_once().await.unwrap();
    let nb = e.acc.list().unwrap().docs[doc_at].clone();
    let pages: Vec<String> = super::account::pdf_pages(&e.acc.content(&nb.id).unwrap()).into_iter().map(|p| p.0).collect();
    assert_eq!(pages.len(), 2, "{:?}", e.log);
    let svg = "reMarkable/Ink/Notes/Second/Notebook page 02.svg";
    let before = e.read_text(svg).await.unwrap();

    // more ink on the added page, in its one layer, where the tablet's pen writes
    let added_file = format!("{}/{}.rm", nb.id, pages[1]);
    let added = e.acc.files(&nb.id).unwrap()[&added_file].clone();
    let tablet = uuid::Uuid::parse_str("aaaaaaaa-0000-4000-8000-00000000000a").unwrap();
    let mut all = read_strokes(&added).unwrap();
    let layer = all[0].layer.clone();
    all.extend(own[..2].iter().cloned());
    let more = write_strokes(&added, &layer, &all, tablet).unwrap();
    e.acc.put_files(&nb.id, &[(added_file.clone(), more.clone())]).unwrap();
    for _ in 0..3 {
        e.run_once().await.unwrap();
    }
    let after = e.read_text(svg).await.unwrap();
    assert_ne!(before, after, "the note's image of the added page shows the new ink: {:?}", e.log);

    // typing on the text page afterwards keeps the added page's ink in the note
    let files = e.acc.files(&nb.id).unwrap();
    let text_file = format!("{}/{}.rm", nb.id, pages[0]);
    let mut f = rmtext::RmFile::parse(&files[&text_file]).unwrap();
    rmtext::apply_text(&mut f, "Second page test\nand more typed", &tablet).unwrap();
    e.acc.put_files(&nb.id, &[(text_file, f.to_bytes())]).unwrap();
    for _ in 0..3 {
        e.run_once().await.unwrap();
    }
    assert!(e.read_note(note).await.unwrap().contains("and more typed"), "{:?}", e.log);
    assert_eq!(e.read_text(svg).await.ok(), Some(after.clone()), "the image of the added page stays: {:?}", e.log);

    // Back to PDF: the added page's ink, old and new, is on the PDF's page
    assert_eq!(e.switch_note(note, "pdf").await.unwrap().0, "pdf");
    let pdf = e.acc.list().unwrap().docs[doc_at].clone();
    let files = e.acc.files(&pdf.id).unwrap();
    let on_pdf: usize = files.iter().filter(|(n, _)| n.ends_with(".rm")).map(|(_, raw)| read_strokes(raw).map(|s| s.len()).unwrap_or(0)).sum();
    assert_eq!(on_pdf, own.len() + 2, "{:?}", e.log);
}

/// Item 6 of the owner's test: a tap on a note's earlier form, sent back by a reMarkable that had not synced, is
/// answered as the note's switch and never makes a notebook of the PDF's text as a document of its own.
#[tokio::test]
async fn a_tap_on_a_note_s_earlier_form_is_never_a_switch_of_its_own() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "hal";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();
    let (note, doc_at) = ("Notes/Twice.md", "Obsidian/Notes/Twice");
    e.vault.write(note, b"Only this", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let pdf = e.acc.list().unwrap().docs[doc_at].clone();
    let rmdoc = st.export_rmdoc(uid, &pdf.id).unwrap();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    assert_eq!(e.switch_note(note, "pdf").await.unwrap().0, "pdf");
    // the first PDF comes back, and the reMarkable's menu asks for it, before any pass took it off again
    st.create_from_rmdoc(uid, &pdf.parent, &rmdoc, None).unwrap();
    e.listing = e.acc.list().unwrap();
    assert_eq!(e.switch_ahead(&pdf.id, "notebook").unwrap().map(|x| x.1), Some(false));
    let (_, _, changed) = e.switch_document(&pdf.id, "notebook").await.unwrap().unwrap();
    assert!(!changed && e.state.switched.is_empty(), "{:?}", e.log);
    e.run_once().await.unwrap();
    let kinds: Vec<String> = st.cached_tree(uid).unwrap().docs.iter().filter(|d| d.meta.document_name == "Twice").map(|d| d.payload_type.clone()).collect();
    assert_eq!(kinds, ["pdf"], "{:?}", e.log);
}

/// Item 7 of the owner's test: a note deleted in Obsidian after switching is deleted for good, every form of it,
/// with nothing in the reMarkable's trash, nothing in Archive and nothing kept on the server.
#[tokio::test]
async fn a_switched_note_deleted_in_obsidian_is_removed_and_nothing_of_it_is_deleted() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "ivy";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();
    let (note, doc_at) = ("Notes/Throwaway.md", "Obsidian/Notes/Throwaway");
    e.vault.write(note, b"Throwaway", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let pdf = e.acc.list().unwrap().docs[doc_at].clone();
    let rmdoc = st.export_rmdoc(uid, &pdf.id).unwrap();
    assert_eq!(e.switch_note(note, "notebook").await.unwrap().0, "notebook");
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note(note, "pdf").await.unwrap().0, "pdf");
    // a husk of the first PDF the reMarkable sent back, in its trash
    let back = st.create_from_rmdoc(uid, "trash", &rmdoc, None).unwrap();
    let key = e.notes.get(note).unwrap().key.clone();
    // the notebook the switch back took off is kept with the note's record
    e.notes.keep(&key, "notebook", &rmdoc).unwrap();
    assert!(!e.notes.kept_list(&key).is_empty());
    e.vault.delete(note).await.unwrap();
    e.run_once().await.unwrap();
    e.run_once().await.unwrap();
    let tree = st.cached_tree(uid).unwrap();
    // the copy and the husk are in the reMarkable's trash: the note is gone from the reMarkable's folders. The
    // notebook that was kept is not deleted with the record: it waits for the server's archive, which takes it
    // once no document of its name stands in the way (here the husk does)
    let left: Vec<&str> = tree.docs.iter().filter(|d| d.meta.document_name == "Throwaway").map(|d| d.meta.parent.as_str()).collect();
    assert_eq!(left, ["trash", "trash"], "{:?}", e.log);
    assert!(tree.find_doc(&back.id).is_ok() && !e.acc.list().unwrap().docs.contains_key(doc_at));
    assert!(e.notes.get(note).is_none());
    let kept: Vec<std::path::PathBuf> = e.notes.orphans().into_iter().flat_map(|o| o.1).collect();
    assert!(kept.len() == 1 || e.log.iter().any(|l| l.contains("Archive:")), "the kept notebook is still there: {kept:?} {:?}", e.log);
    assert!(!e.log.iter().any(|l| l.contains("ERROR")), "{:?}", e.log);
}

/// A notebook whose strokes sit in a group inside their layer, as software 3.29 writes grouped strokes, switches back
/// to a PDF: its handwriting comes off the pages, it becomes the one document of its name, and no notebook is left
/// beside it. Once such a switch was refused, and before that the reMarkable showed both forms.
#[tokio::test]
async fn a_notebook_with_grouped_strokes_switches_to_a_pdf() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "jo";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let names = |st: &crate::storage::Storage| -> Vec<String> { st.cached_tree(uid).unwrap().docs.iter().filter(|d| d.meta.document_name == "Grouped").map(|d| d.payload_type.clone()).collect() };

    for kept in [true, false] {
        // with a PDF kept for it (a PDF switched to a notebook), and without (a notebook of the reMarkable's)
        e.listing = e.acc.list().unwrap();
        let nb = if kept {
            let pdf = super::anydoc::test_pdf(&[("A page", 0)]);
            let id = e.acc.put_pdf(&mut e.listing, "", "Grouped", &pdf).unwrap();
            e.listing = e.acc.list().unwrap();
            assert!(e.switch_document(&id, "notebook").await.unwrap().unwrap().2, "{:?}", e.log);
            e.acc.list().unwrap().docs["Grouped"].clone()
        } else {
            e.acc.put_notebook(&mut e.listing, "", "Grouped", &ink, "aaaaaaaa-0000-4000-8000-00000000000a", false).unwrap();
            e.acc.list().unwrap().docs["Grouped"].clone()
        };
        // a page of it written on, its strokes grouped
        let files = e.acc.files(&nb.id).unwrap();
        let page = files.keys().find(|n| n.ends_with(".rm")).unwrap().clone();
        e.acc.put_files(&nb.id, &[(page.clone(), super::carry::nested_page(&ink))]).unwrap();
        e.listing = e.acc.list().unwrap();
        // accepted while the reMarkable waits for the answer, then carried out
        let ahead = e.switch_ahead(&nb.id, "pdf");
        assert!(ahead.is_ok(), "kept {kept}: {ahead:?} {:?}", e.log);
        let res = e.switch_document(&nb.id, "pdf").await;
        assert!(res.as_ref().is_ok_and(|r| r.as_ref().is_some_and(|r| r.2)), "kept {kept}: {res:?} {:?}", e.log);
        assert_eq!(names(&st), ["pdf"], "kept {kept}: {:?}", e.log);
        assert!(!e.log.iter().any(|l| l.contains("ERROR") || l.contains("could not be taken off")), "kept {kept}: {:?}", e.log);
        e.listing = e.acc.list().unwrap();
        e.acc.delete(&mut e.listing, "Grouped").unwrap();
        e.state.switched.clear();
    }
}

/// A copy of a kept form that an earlier switch left on the reMarkable, beside the other form, does not stop the next
/// switch: it is the same document, so it becomes the PDF in its place and nothing is there twice. Once the switch
/// was answered as going ahead and then failed with "already exists".
#[tokio::test]
async fn a_copy_left_by_an_earlier_switch_does_not_stop_the_next() {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    let uid = "lou";
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    let docs = |st: &crate::storage::Storage| -> Vec<(String, String)> {
        st.cached_tree(uid).unwrap().docs.iter().filter(|d| d.meta.document_name == "Font Reference" && d.meta.parent != super::account::TRASH).map(|d| (d.entry.entry_name.clone(), d.payload_type.clone())).collect()
    };

    // a PDF made a notebook: the PDF is kept on the server
    e.listing = e.acc.list().unwrap();
    let pdf = super::anydoc::test_pdf(&[("A page", 0)]);
    let pdf_id = e.acc.put_pdf(&mut e.listing, "", "Font Reference", &pdf).unwrap();
    e.listing = e.acc.list().unwrap();
    assert!(e.switch_document(&pdf_id, "notebook").await.unwrap().unwrap().2, "{:?}", e.log);
    let nb = e.acc.list().unwrap().docs["Font Reference"].clone();
    let key = e.state.switched.iter().find(|(_, s)| s.id == nb.id).map(|(k, _)| k.clone()).unwrap();
    // the kept PDF brought back beside the notebook, under its own id, as a failed switch once did
    let kept = e.switched_kept(&key, "pdf").unwrap();
    let left = st.create_from_rmdoc(uid, "", &kept, None).unwrap();
    assert_eq!(left.id, pdf_id);
    st.update_blob_document(uid, &pdf_id, "Font Reference", "").unwrap();
    assert_eq!(docs(&st).len(), 2);

    // Convert to PDF: accepted before the answer, and carried out with that copy as the PDF
    e.listing = e.acc.list().unwrap();
    assert_eq!(e.switch_ahead(&nb.id, "pdf").unwrap().map(|x| (x.0, x.1)), Some(("pdf".into(), true)));
    let res = e.switch_document(&nb.id, "pdf").await;
    assert!(res.as_ref().is_ok_and(|r| r.as_ref().is_some_and(|r| r.2)), "{res:?} {:?}", e.log);
    assert_eq!(docs(&st), [(pdf_id.clone(), "pdf".to_string())], "{:?}", e.log);
    assert!(!e.log.iter().any(|l| l.contains("already exists") || l.contains("did not go through")), "{:?}", e.log);
}

/// The cloud patches' own token: the Home cloud page and Archive to server of a tablet still paired with the account,
/// with no Obsidian sync; nothing else.
#[tokio::test]
async fn the_cloud_patches_token_shows_the_cloud_and_archives_without_obsidian() {
    use serde_json::{json, Value};
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = crate::config::Config::for_tests();
    cfg.data_dir = dir.path().to_path_buf();
    let app = crate::api::App::new(Arc::new(cfg)).unwrap();
    let uid = "cloudonly";
    let device = "RM03A0000000000";
    app.st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    app.st.create_empty_root(uid).unwrap();
    app.db.device_paired(uid, device, "a tablet").unwrap();
    let token = "c".repeat(40);
    let info = crate::link::LinkInfo { linked: true, cloud_token: crate::link::proxy::sha256(token.as_bytes()), cloud_uid: uid.into(), ..Default::default() };
    std::fs::create_dir_all(dir.path().join("tablets").join(device)).unwrap();
    app.links.save(device, &info).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let router = crate::api::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let http = reqwest::Client::new();
    let ask = |post: Option<Value>, path: &'static str, token: String| {
        let (http, base) = (http.clone(), base.clone());
        async move {
            let rq = match post {
                Some(body) => http.post(format!("{base}{path}")).json(&body),
                None => http.get(format!("{base}{path}")),
            };
            let r = rq.bearer_auth(token).send().await.unwrap();
            let code = r.status().as_u16();
            (code, r.text().await.unwrap())
        }
    };

    // the server and nothing of an integration the account does not have
    let (code, said) = ask(None, "/api/v1/status", token.clone()).await;
    let v: Value = serde_json::from_str(&said).unwrap();
    assert!(code == 200 && v["ok"] == json!(true) && v.get("livesync").is_none() && v.get("paprika").is_none() && v.get("paused").is_none(), "{said}");
    // no Obsidian sync to pause
    assert_eq!(ask(Some(json!({"paused": true})), "/api/v1/pause", token.clone()).await.0, 404);
    // a document goes to the server's archive
    let ink = std::fs::read(format!("{}/tests/fixtures/rm6/writing_tools.rm", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let doc = app.st.create_from_rmdoc(uid, "", &notebook_zip("eeeeeeee-0000-4000-8000-000000000001", "Sketch", "", &ink), None).unwrap();
    let (code, said) = ask(Some(json!({"id": format!("{{{}}}", doc.id)})), "/api/v1/archive", token.clone()).await;
    assert_eq!(code, 200, "{said}");
    assert_eq!(app.db.archive_list(uid).unwrap().len(), 1);
    // again: the server no longer has it in the account
    let (code, said) = ask(Some(json!({"id": doc.id})), "/api/v1/archive", token.clone()).await;
    assert!(code == 404 && said.contains("not seen"), "{said}");
    // nothing answers with the token, and a wrong one is refused
    for (_, said) in [ask(None, "/api/v1/status", "x".repeat(40)).await, ask(Some(json!({"id": "x"})), "/api/v1/archive", "x".repeat(40)).await] {
        assert!(!said.contains(&token));
    }
    assert_eq!(ask(None, "/api/v1/status", "x".repeat(40)).await.0, 401);
    assert_eq!(ask(Some(json!({"id": doc.id})), "/api/v1/archive", token[..39].to_string()).await.0, 401);
    // nor does it reach the sync API, or rmObsidian's switch
    assert_eq!(ask(Some(json!({"id": doc.id, "to": "pdf"})), "/obsidian/api/switch", token.clone()).await.0, 401);
    assert!(ask(None, "/doc/v2/files", token.clone()).await.0 >= 400);
    // a tablet removed from the account: its token stops working at once, and is forgotten
    app.db.remove_device(uid, device).unwrap();
    assert_eq!(ask(None, "/api/v1/status", token.clone()).await.0, 401);
    app.links.drop_cloud_token(device);
    assert!(app.links.info(device).unwrap().cloud_token.is_empty() && app.links.cloud_user(&token).is_none());
}

/// A vault of its own and an account, for a test that starts the engine more than once.
async fn vault_and_account(uid: &str) -> (tempfile::TempDir, Arc<crate::storage::Storage>, Link) {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    (dir, st, link)
}

/// A start that cannot read the settings file does not know what is chosen. It waits: nothing is sent, imported or
/// removed on either side, whether the file is missing or holds something that is not settings, and the sync goes
/// on as before once the file is read.
#[tokio::test]
async fn a_start_without_the_settings_file_moves_nothing() {
    for unreadable in [false, true] {
        let uid = if unreadable { "ursula" } else { "absent" };
        let (dir, st, link) = vault_and_account(uid).await;
        let work = st.create_blob_folder(uid, "Work", "").unwrap();
        let tablet = uuid::Uuid::parse_str("aaaaaaaa-0000-0000-0000-000000000000").unwrap();
        let page = rmtext::page_with_text("# Plan\nHello", &tablet).unwrap();
        st.create_from_rmdoc(uid, &work.id, &notebook_zip("22222222-0000-0000-0000-000000000002", "Week", &work.id, &page), None).unwrap();
        let state = dir.path().join("obsidian-state.json");
        let settings = serde_json::json!({"import": {"Work": true}, "send": {"Notes": true}});
        let cover = "reMarkable/Work/Week/Week.md";
        {
            let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link.clone(), state.clone()).await.unwrap();
            e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD).await.unwrap();
            for n in 0..3 {
                e.vault.write(&format!("Notes/Note {n}.md"), format!("Note {n} has a line of its own to send.").as_bytes(), OLD).await.unwrap();
            }
            e.run_once().await.unwrap();
            assert!(e.exists(cover) && e.notes.len() == 3 && !e.status_value()["waitingForSettings"].as_bool().unwrap(), "{:?}", e.log);
            // the settings file is lost, or holds something else, while the server is down
            if unreadable {
                e.vault.write(SETTINGS_FILE, b"not settings", OLD + 1).await.unwrap();
            } else {
                e.vault.delete(SETTINGS_FILE).await.unwrap();
            }
        }
        let docs_before: Vec<String> = st.cached_tree(uid).unwrap().docs.iter().map(|d| format!("{} {}", d.entry.entry_name, d.entry.hash)).collect();

        let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link.clone(), state.clone()).await.unwrap();
        // the start goes by what the file last held, not by "nothing chosen"
        assert_eq!(e.settings.send.get("Notes"), Some(&true), "{:?}", e.settings.send);
        for _ in 0..2 {
            e.run_once().await.unwrap();
        }
        let docs_after: Vec<String> = st.cached_tree(uid).unwrap().docs.iter().map(|d| format!("{} {}", d.entry.entry_name, d.entry.hash)).collect();
        assert_eq!(docs_after, docs_before, "nothing left the reMarkable: {:?}", e.log);
        let listed = e.acc.list().unwrap();
        for n in 0..3 {
            assert!(listed.docs.contains_key(&format!("Obsidian/Notes/Note {n}")) && e.notes.contains_key(&format!("Notes/Note {n}.md")), "{:?}", e.log);
        }
        assert!(e.exists(cover) && e.notes.notebooks.values().any(|k| k.on), "the notebook's notes stay: {:?}", e.log);
        assert!(e.state.trash.is_empty() && e.state.waiting.is_none(), "{:?}", e.state.trash);
        assert_eq!(e.status_value()["waitingForSettings"], true);
        assert_eq!(e.log.iter().filter(|l| l.contains("waiting for the settings file")).count(), 1, "said once: {:?}", e.log);
        // a note written meanwhile waits too
        e.vault.write("Notes/Late.md", b"Written while the settings file was away.", OLD).await.unwrap();
        e.run_once().await.unwrap();
        assert!(!e.acc.list().unwrap().docs.contains_key("Obsidian/Notes/Late"), "{:?}", e.log);

        // the file is back: the sync goes on, and nothing was lost
        e.vault.write(SETTINGS_FILE, settings.to_string().as_bytes(), OLD + 2).await.unwrap();
        e.run_once().await.unwrap();
        assert_eq!(e.status_value()["waitingForSettings"], false);
        let listed = e.acc.list().unwrap();
        assert!(listed.docs.contains_key("Obsidian/Notes/Late") && listed.docs.contains_key("Obsidian/Notes/Note 0") && e.exists(cover), "{:?}", e.log);
        assert!(e.state.trash.is_empty() && e.notes.len() == 4, "{:?}", e.log);
    }
}

/// Switching a folder off takes its notes' copies off the reMarkable, and a notebook folder's notes out of the vault.
/// More than a few at once wait for the OK like any other removal: a settings file read wrong looks the same.
#[tokio::test]
async fn switching_off_a_folder_with_many_notes_waits_for_the_ok() {
    let uid = "many";
    let (dir, st, link) = vault_and_account(uid).await;
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true, "Few": true}}).to_string().as_bytes(), OLD).await.unwrap();
    for n in 0..6 {
        e.vault.write(&format!("Notes/Note {n}.md"), format!("Note {n} has a line of its own to send.").as_bytes(), OLD).await.unwrap();
    }
    e.vault.write("Few/One.md", b"The only note of its folder, long enough to send.", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.notes.len(), 7, "{:?}", e.log);

    // one note's folder switched off: carried out at once
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD + 1).await.unwrap();
    e.run_once().await.unwrap();
    assert!(!e.notes.contains_key("Few/One.md") && e.state.waiting.is_none() && e.exists("Few/One.md"), "{:?}", e.log);
    assert!(!e.acc.list().unwrap().docs.contains_key("Obsidian/Few/One"), "{:?}", e.log);

    // six at once: held
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {}}).to_string().as_bytes(), OLD + 2).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let waiting = e.state.waiting.clone().expect("six removals wait");
    assert_eq!(waiting.count, 6);
    let listed = e.acc.list().unwrap();
    assert!((0..6).all(|n| listed.docs.contains_key(&format!("Obsidian/Notes/Note {n}"))) && e.notes.len() == 6 && e.state.trash.is_empty(), "{:?}", e.log);

    // the folder switched on again: nothing waits, nothing moved
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD + 3).await.unwrap();
    e.run_once().await.unwrap();
    assert!(e.state.waiting.is_none() && e.notes.len() == 6, "{:?}", e.log);

    // switched off and allowed: carried out
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {}}).to_string().as_bytes(), OLD + 4).await.unwrap();
    e.run_once().await.unwrap();
    let wid = e.state.waiting.clone().unwrap().id;
    e.state.approved.push(wid);
    e.run_once().await.unwrap();
    assert!(e.state.waiting.is_none() && e.notes.is_empty(), "{:?}", e.log);
    assert!(!e.acc.list().unwrap().docs.keys().any(|k| k.starts_with("Obsidian/Notes/Note")), "{:?}", e.log);
    assert!((0..6).all(|n| e.exists(&format!("Notes/Note {n}.md"))), "the notes stay in the vault");
}

/// A note renamed in the vault arrives as a note that is gone and a new one. Its notebook on the reMarkable, with
/// what is written in it, stays the same document under the new name; nothing is removed and nothing is sent anew.
#[tokio::test]
async fn a_renamed_note_keeps_its_notebook_and_what_is_written_in_it() {
    let uid = "rena";
    let (dir, st, link) = vault_and_account(uid).await;
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true, "Other": true}}).to_string().as_bytes(), OLD).await.unwrap();
    let text = b"# Trip\nPack the bags, book the train and call the hotel before Friday.\n";
    e.vault.write("Notes/Trip.md", text, OLD).await.unwrap();
    e.vault.write("Notes/Plain.md", b"A note that stays a PDF, with a line of its own.", OLD).await.unwrap();
    e.vault.write("Other/Stays.md", b"A note that keeps the other folder in the vault.", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note("Notes/Trip.md", "notebook").await.unwrap().0, "notebook");
    e.run_once().await.unwrap();
    let nb = e.acc.list().unwrap().docs["Obsidian/Notes/Trip"].clone();
    // written on, on the reMarkable
    let files = |id: &str| -> Vec<(String, String)> { st.cached_tree(uid).unwrap().find_doc(id).unwrap().files.iter().map(|f| (f.entry_name.clone(), f.hash.clone())).collect() };
    let pages_before: Vec<(String, String)> = files(&nb.id).into_iter().filter(|f| f.0.ends_with(".rm")).collect();
    assert!(!pages_before.is_empty(), "the notebook has its pages");
    let pdf = e.acc.list().unwrap().docs["Obsidian/Notes/Plain"].clone();

    // renamed, and the other one moved to another folder: LiveSync deletes the old path and writes the new one
    let now = e.read("Notes/Trip.md").await.unwrap();
    e.vault.delete("Notes/Trip.md").await.unwrap();
    e.vault.write("Notes/Journey.md", &now, OLD).await.unwrap();
    e.vault.delete("Notes/Plain.md").await.unwrap();
    e.vault.write("Other/Plain.md", b"A note that stays a PDF, with a line of its own.", OLD).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let listed = e.acc.list().unwrap();
    assert_eq!(listed.docs.get("Obsidian/Notes/Journey").map(|n| n.id.clone()), Some(nb.id.clone()), "the same notebook, renamed: {:?}", e.log);
    assert_eq!(listed.docs.get("Obsidian/Other/Plain").map(|n| n.id.clone()), Some(pdf.id.clone()), "the same PDF, moved: {:?}", e.log);
    assert!(!listed.docs.contains_key("Obsidian/Notes/Trip") && !listed.docs.contains_key("Obsidian/Notes/Plain"), "{:?}", e.log);
    let pages_after: Vec<(String, String)> = files(&nb.id).into_iter().filter(|f| f.0.ends_with(".rm")).collect();
    assert_eq!(pages_after, pages_before, "what is written in it is as it was");
    assert!(e.notes.contains_key("Notes/Journey.md") && e.notes.contains_key("Other/Plain.md") && e.notes.len() == 3, "{:?}", e.log);
    assert!(e.notes["Notes/Journey.md"].notebook(), "still a notebook");
    assert!(e.state.trash.is_empty() && e.state.waiting.is_none() && !e.log.iter().any(|l| l.contains("Removal:") || l.contains("ERROR")), "{:?}", e.log);
    assert_eq!(st.cached_tree(uid).unwrap().docs.iter().filter(|d| d.meta.parent == "trash").count(), 0, "nothing went to the trash");
}

/// With handwriting kept, a note deleted in the vault whose document is a notebook, or is written on: the document
/// goes to Archive with everything in it, whatever is chosen for removals.
#[tokio::test]
async fn a_deleted_note_s_notebook_goes_to_archive() {
    let uid = "arch";
    let (dir, st, link) = vault_and_account(uid).await;
    let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    e.request("keepHandwriting", Some("on"), None, None, "the test").await;
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}, "deletions": {"removal": "permanent"}}).to_string().as_bytes(), OLD).await.unwrap();
    e.vault.write("Notes/Trip.md", b"# Trip\nPack the bags, book the train and call the hotel before Friday.\n", OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.switch_note("Notes/Trip.md", "notebook").await.unwrap().0, "notebook");
    e.run_once().await.unwrap();
    let nb = e.acc.list().unwrap().docs["Obsidian/Notes/Trip"].clone();
    let hashes = |id: &str| -> Vec<String> { st.cached_tree(uid).unwrap().find_doc(id).unwrap().files.iter().filter(|f| f.entry_name.ends_with(".rm")).map(|f| f.hash.clone()).collect() };
    let before = hashes(&nb.id);
    e.vault.delete("Notes/Trip.md").await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    let listed = e.acc.list().unwrap();
    assert_eq!(listed.docs.get("Obsidian/Archive/Notes/Trip").map(|n| n.id.clone()), Some(nb.id.clone()), "{:?} {:?}", listed.docs.keys().collect::<Vec<_>>(), e.log);
    assert_eq!(hashes(&nb.id), before);
    assert!(e.notes.is_empty(), "{:?}", e.log);
}

/// An engine on a new database of the fake (or a given) CouchDB, the vault's names keeping their case or not.
async fn renaming_engine(case_sensitive: bool, uid: &str) -> (tempfile::TempDir, Engine) {
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url.clone(), couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, encrypt: true, passphrase: "flow-pass".into(), use_path_obfuscation: true, e2ee_algorithm: "v2".into(), handle_filename_case_sensitive: case_sensitive, ..Default::default() };
    let (dir, st) = storage();
    let st = Arc::new(st);
    st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    st.create_empty_root(uid).unwrap();
    let e = Engine::open(st, crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
    (dir, e)
}

/// Requests as files: the status says the server reads them; they run by `at`, the newest switch of a kind stands,
/// each is deleted once done and its id is in `done`; a file that is not a request is left alone.
#[tokio::test]
async fn the_plugin_asks_through_request_files() {
    let (_dir, mut e) = renaming_engine(true, "erin").await;
    let listed = |e: &Engine| crate::integrations::vault_files(&e.acc.st.get_user("erin").unwrap());
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();
    e.run_once().await.unwrap();
    assert_eq!(e.status_value()["requestFiles"], serde_json::json!(true));
    let put = |id: &str, body: serde_json::Value| (format!("{REQUESTS_DIR}/{id}.json"), body.to_string().into_bytes());
    let ms = |ago_days: f64| ((now() - ago_days * 86400.0) * 1000.0) as i64;
    // asked on, then off, then on again: the last word stands, the two before it are done unrun
    for (path, data) in [
        put("on1", serde_json::json!({"id": "on1", "type": "importFiles", "target": "on", "at": ms(0.4)})),
        put("off2", serde_json::json!({"id": "off2", "type": "importFiles", "target": "off", "at": ms(0.3)})),
        put("on3", serde_json::json!({"id": "on3", "type": "importFiles", "target": "on", "at": ms(0.2)})),
        put("s4", serde_json::json!({"id": "s4", "type": "sync", "at": ms(0.35)})),
        put("nope", serde_json::json!({"id": "other", "type": "importFiles", "target": "off"})),
    ] {
        e.vault.write(&path, &data, OLD + 1).await.unwrap();
    }
    e.vault.write(&format!("{REQUESTS_DIR}/Notes.md"), b"not a request", OLD + 1).await.unwrap();
    e.run_once().await.unwrap();
    assert!(listed(&e), "{:?}", e.log);
    for id in ["on1", "off2", "on3", "s4"] {
        assert!(e.state.done.iter().any(|x| x == id), "{id}: {:?}", e.state.done);
        assert!(!e.exists(&format!("{REQUESTS_DIR}/{id}.json")), "{id} is deleted once done");
    }
    assert_eq!(e.log.iter().filter(|l| l.contains("gives way to a newer request")).count(), 2, "{:?}", e.log);
    assert!(e.exists(&format!("{REQUESTS_DIR}/nope.json")) && e.exists(&format!("{REQUESTS_DIR}/Notes.md")));
    assert!(!e.state.done.iter().any(|x| x == "other"));
    assert_eq!(e.log.iter().filter(|l| l.contains("is left as it is")).count(), 2, "{:?}", e.log);
    // said once only, and a request done already is not run again when its file comes back
    e.vault.write(&format!("{REQUESTS_DIR}/off2.json"), serde_json::json!({"id": "off2", "type": "importFiles", "target": "off", "at": ms(0.1)}).to_string().as_bytes(), OLD + 2).await.unwrap();
    e.run_once().await.unwrap();
    assert!(listed(&e) && !e.exists(&format!("{REQUESTS_DIR}/off2.json")), "{:?}", e.log);
    assert_eq!(e.log.iter().filter(|l| l.contains("is left as it is")).count(), 2, "{:?}", e.log);

    // an emptyTrash from before the done window comes back (a device offline for a month): closed, never run, as are
    // one with no time and one dated two days ahead (a wrong clock)
    e.vault.write("reMarkable/Trash/Old.md", b"old", OLD + 3).await.unwrap();
    e.state.trash.push(TrashItem { id: "t1".into(), r#where: "vault".into(), path: "reMarkable/Trash/Old.md".into(), from: "Notes/Old.md".into(), at: now() as i64 });
    for (path, data) in [
        put("old5", serde_json::json!({"id": "old5", "type": "emptyTrash", "at": ms(DONE_DAYS + 1.0)})),
        put("bare6", serde_json::json!({"id": "bare6", "type": "emptyTrash"})),
        put("ahead7", serde_json::json!({"id": "ahead7", "type": "emptyTrash", "at": ms(-2.0)})),
    ] {
        e.vault.write(&path, &data, OLD + 3).await.unwrap();
    }
    e.run_once().await.unwrap();
    assert_eq!(e.state.trash.len(), 1, "nothing is emptied: {:?}", e.log);
    for id in ["old5", "bare6", "ahead7"] {
        assert!(e.state.done.iter().any(|x| x == id) && !e.exists(&format!("{REQUESTS_DIR}/{id}.json")), "{id}: {:?}", e.log);
    }
    assert_eq!(e.log.iter().filter(|l| l.contains("closed without being run")).count(), 3, "{:?}", e.log);
}

const OLD_SETTINGS: &str = "reMarkable/rMObsidian settings.json";
/// What the plugin asks for through the settings file's requests: a sync, and the vault under Import files. A file
/// written without them, as an older plugin writes it, changes nothing.
#[tokio::test]
async fn the_plugin_asks_for_a_sync_and_for_import_files() {
    let (_dir, mut e) = renaming_engine(true, "dora").await;
    let listed = |e: &Engine| crate::integrations::vault_files(&e.acc.st.get_user("dora").unwrap());
    let write = |requests: serde_json::Value, at: i64| (serde_json::json!({"send": {"Notes": true}, "requests": requests}).to_string().into_bytes(), at);
    let (d, at) = write(serde_json::json!([{"id": "s1", "type": "sync"}, {"id": "i1", "type": "importFiles", "target": "on"}]), OLD);
    e.vault.write(SETTINGS_FILE, &d, at).await.unwrap();
    e.run_once().await.unwrap();
    assert!(listed(&e) && e.state.done.iter().any(|x| x == "s1") && e.state.done.iter().any(|x| x == "i1"), "{:?}", e.log);
    assert!(e.log.iter().any(|l| l.contains("Sync: asked for from the plugin")) && e.log.iter().any(|l| l.contains("Import files: the vault is listed")), "{:?}", e.log);
    let status = e.status_value();
    assert_eq!((status["importFiles"].clone(), status["menu"].clone()), (serde_json::json!(true), serde_json::Value::Null));

    // the file as an older plugin rewrites it, without the requests, and one with a field of that name: nothing changes
    e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}, "importFiles": false, "requests": []}).to_string().as_bytes(), OLD + 1).await.unwrap();
    e.run_once().await.unwrap();
    assert!(listed(&e), "{:?}", e.log);
    // anything but on and off is not taken; the same request again is done once
    let (d, at) = write(serde_json::json!([{"id": "i1", "type": "importFiles", "target": "off"}, {"id": "i2", "type": "importFiles", "target": "false"}, {"id": "i3", "type": "importFiles"}]), OLD + 2);
    e.vault.write(SETTINGS_FILE, &d, at).await.unwrap();
    e.run_once().await.unwrap();
    assert!(listed(&e) && e.state.done.iter().any(|x| x == "i2"), "{:?}", e.log);
    let (d, at) = write(serde_json::json!([{"id": "i4", "type": "importFiles", "target": "off"}]), OLD + 3);
    e.vault.write(SETTINGS_FILE, &d, at).await.unwrap();
    e.run_once().await.unwrap();
    assert!(!listed(&e) && e.status_value()["importFiles"] == serde_json::json!(false), "{:?}", e.log);

    // the menu's last use, as the sync loop hands it over
    e.menu = Some((1_700_000_000, "Convert to PDF".into()));
    assert_eq!(e.status_value()["menu"], serde_json::json!({"at": 1_700_000_000, "what": "Convert to PDF"}));
}

/// One note sent, switched to a notebook and deleted in the vault. The notebook's id.
async fn deleted_note_s_notebook(e: &mut Engine, name: &str) -> String {
    let rel = format!("Notes/{name}.md");
    e.vault.write(&rel, b"# Trip\nPack the bags, book the train and call the hotel before Friday.\n", OLD).await.unwrap();
    e.run_once().await.unwrap();
    let switched = e.switch_note(&rel, "notebook").await;
    assert_eq!(switched.as_ref().map(|s| s.0.as_str()).ok(), Some("notebook"), "{name}: {switched:?} {:?}", e.log);
    e.run_once().await.unwrap();
    let id = e.acc.list().unwrap().docs[&format!("Obsidian/Notes/{name}")].id.clone();
    e.vault.delete(&rel).await.unwrap();
    for _ in 0..2 {
        e.run_once().await.unwrap();
    }
    id
}

/// Handwriting is not kept unless asked for: a deleted note's notebook follows the rule for removals, to the
/// reMarkable's trash or deleted for good. Keeping is asked for by a request and held by the server: a settings
/// file written without it, or with a field of that name, changes nothing, and the choice outlives a restart.
#[tokio::test]
async fn a_deleted_note_s_notebook_follows_the_removal_rule_unless_handwriting_is_kept() {
    for (uid, permanent) in [("ink-trash", false), ("ink-gone", true)] {
        let (dir, st, link) = vault_and_account(uid).await;
        let state = dir.path().join("obsidian-state.json");
        let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link.clone(), state.clone()).await.unwrap();
        let removal = if permanent { serde_json::json!({"removal": "permanent", "agreed": true}) } else { serde_json::json!({"removal": "trash"}) };
        let settings = |extra: serde_json::Value| {
            let mut v = serde_json::json!({"send": {"Notes": true}, "deletions": removal.clone()});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            v.to_string().into_bytes()
        };
        e.vault.write(SETTINGS_FILE, &settings(serde_json::json!({})), OLD).await.unwrap();
        // a note that stays, so the folder is never empty and stays chosen
        e.vault.write("Notes/Stay.md", b"# Stay\nThis note stays where it is, all through the test.\n", OLD).await.unwrap();
        let parent_of_doc = |id: &str| st.cached_tree(uid).unwrap().docs.iter().find(|d| d.entry.entry_name == id).map(|d| d.meta.parent.clone());

        // the missing field, which is every setup from before: not kept
        assert!(!e.state.keep_handwriting && e.status_value()["keepHandwriting"] == serde_json::json!(false));
        let first = deleted_note_s_notebook(&mut e, "First").await;
        let listed = e.acc.list().unwrap();
        assert!(!listed.docs.keys().any(|p| p.starts_with("Obsidian/Archive")), "{:?} {:?}", listed.docs.keys().collect::<Vec<_>>(), e.log);
        if permanent {
            assert_eq!(parent_of_doc(&first), None, "deleted for good: {:?}", e.log);
        } else {
            assert_eq!(parent_of_doc(&first).as_deref(), Some("trash"), "in the reMarkable's trash: {:?}", e.log);
        }

        // a field of that name in the settings file is not read
        e.vault.write(SETTINGS_FILE, &settings(serde_json::json!({"keepHandwriting": true, "ink": {"keep": true}})), OLD + 1).await.unwrap();
        e.run_once().await.unwrap();
        assert!(!e.state.keep_handwriting, "{:?}", e.log);

        // asked for by a request: kept, and the next notebook goes to Archive
        e.vault.write(SETTINGS_FILE, &settings(serde_json::json!({"requests": [{"id": "k1", "type": "keepHandwriting", "target": "on"}, {"id": "k0", "type": "keepHandwriting", "target": "yes"}]})), OLD + 2).await.unwrap();
        e.run_once().await.unwrap();
        assert!(e.state.keep_handwriting && e.status_value()["keepHandwriting"] == serde_json::json!(true), "{:?}", e.log);
        let second = deleted_note_s_notebook(&mut e, "Second").await;
        assert_eq!(e.acc.list().unwrap().docs.get("Obsidian/Archive/Notes/Second").map(|n| n.id.clone()), Some(second.clone()), "{:?}", e.log);

        // the file as an older plugin rewrites it, without the request: still kept, also after a restart
        e.vault.write(SETTINGS_FILE, &settings(serde_json::json!({"requests": []})), OLD + 3).await.unwrap();
        e.run_once().await.unwrap();
        drop(e);
        let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, state).await.unwrap();
        e.run_once().await.unwrap();
        assert!(e.state.keep_handwriting, "{:?}", e.log);
        // what is in Archive already stays there when keeping is switched off again
        e.request("keepHandwriting", Some("off"), None, None, "the test").await;
        e.run_once().await.unwrap();
        assert!(!e.state.keep_handwriting && e.acc.list().unwrap().docs.contains_key("Obsidian/Archive/Notes/Second"), "{:?}", e.log);
    }
}

/// Notebooks of notes whose folder is no longer sent are removals like any other: more than a few wait for the OK,
/// kept or not. Allowed, they go to the reMarkable's trash; with handwriting kept, to Archive. A document kept
/// with a note's record follows in the same way, and is not deleted while removals use the trash.
#[tokio::test]
async fn the_notebooks_of_a_folder_no_longer_sent_wait_for_the_ok() {
    for (uid, keep) in [("guard-off", false), ("guard-keep", true)] {
        let (dir, st, link) = vault_and_account(uid).await;
        let mut e = Engine::open(st.clone(), crate::hub::Hub::new(), None, uid, link, dir.path().join("obsidian-state.json")).await.unwrap();
        if keep {
            e.request("keepHandwriting", Some("on"), None, None, "the test").await;
        }
        e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {"Notes": true}}).to_string().as_bytes(), OLD).await.unwrap();
        for n in 0..6 {
            e.vault.write(&format!("Notes/Note {n}.md"), format!("# Note {n}\nNote {n} has a line of its own to send, and one more.\n").as_bytes(), OLD).await.unwrap();
        }
        e.run_once().await.unwrap();
        let mut ids = Vec::new();
        for n in 0..6 {
            assert_eq!(e.switch_note(&format!("Notes/Note {n}.md"), "notebook").await.unwrap().0, "notebook");
            e.run_once().await.unwrap();
            ids.push(e.acc.list().unwrap().docs[&format!("Obsidian/Notes/Note {n}")].id.clone());
        }
        // a PDF kept with the first note's record, as a switch leaves one
        let key = e.notes.get("Notes/Note 0.md").unwrap().key.clone();
        let spare = st.create_from_rmdoc(uid, "", &st.export_rmdoc(uid, &ids[1]).unwrap(), Some("11111111-1111-4111-8111-111111111111")).unwrap();
        st.update_blob_document(uid, &spare.id, "Spare of note 0", "").unwrap();
        let rmdoc = st.export_rmdoc(uid, &spare.id).unwrap();
        st.delete_blob_document(uid, &spare.id).unwrap();
        e.notes.keep(&key, "notebook", &rmdoc).unwrap();
        let parent = |id: &str| st.cached_tree(uid).unwrap().docs.iter().find(|d| d.entry.entry_name == id).map(|d| d.meta.parent.clone());
        let folders: Vec<Option<String>> = ids.iter().map(|id| parent(id)).collect();

        e.vault.write(SETTINGS_FILE, serde_json::json!({"send": {}}).to_string().as_bytes(), OLD + 1).await.unwrap();
        for _ in 0..2 {
            e.run_once().await.unwrap();
        }
        let waiting = e.state.waiting.clone().expect("six removals wait");
        assert_eq!(waiting.count, 6, "{:?}", e.log);
        assert_eq!(ids.iter().map(|id| parent(id)).collect::<Vec<_>>(), folders, "nothing moved while it waits: {:?}", e.log);
        assert!(!e.notes.kept_list(&key).is_empty(), "the kept document waits too");

        e.state.approved.push(waiting.id);
        for _ in 0..2 {
            e.run_once().await.unwrap();
        }
        assert!(e.state.waiting.is_none() && e.notes.is_empty(), "{:?}", e.log);
        let listed = e.acc.list().unwrap();
        let tree = st.cached_tree(uid).unwrap();
        let spare_at: Vec<&str> = tree.docs.iter().filter(|d| d.meta.document_name == "Spare of note 0").map(|d| d.meta.parent.as_str()).collect();
        if keep {
            assert!((0..6).all(|n| listed.docs.get(&format!("Obsidian/Archive/Notes/Note {n}")).map(|d| &d.id) == Some(&ids[n])), "{:?} {:?}", listed.docs.keys().collect::<Vec<_>>(), e.log);
            assert!(spare_at.is_empty() && e.log.iter().any(|l| l.contains("Archive: \"Spare of note 0\"")), "{spare_at:?} {:?}", e.log);
        } else {
            assert!(ids.iter().all(|id| parent(id).as_deref() == Some("trash")), "{:?}", e.log);
            assert!(!listed.docs.keys().any(|p| p.starts_with("Obsidian/Archive")), "{:?}", listed.docs.keys().collect::<Vec<_>>());
            assert_eq!(spare_at, ["trash"], "{:?}", e.log);
        }
        assert!(e.notes.orphans().is_empty() && (0..6).all(|n| e.exists(&format!("Notes/Note {n}.md"))), "{:?}", e.log);
    }
}

const OLD_STATUS: &str = "reMarkable/rMObsidian status.json";

#[tokio::test]
async fn the_settings_file_gets_its_new_spelling_in_place_where_case_is_ignored() {
    let (_dir, mut e) = renaming_engine(false, "carol").await;
    let a = serde_json::json!({"send": {"Notes": true}}).to_string();
    let b = serde_json::json!({"send": {"Work": true}}).to_string();

    // neither spelling: nothing is made, nothing is chosen
    e.refresh_index().await.unwrap();
    e.read_settings().await;
    assert!(e.spelling_of(SETTINGS_FILE).is_none() && !e.settings_known);

    // a write under the new spelling while the vault holds the old one is refused: one document, and the writer
    // did not know it was there. Nothing is lost
    e.vault.write(OLD_SETTINGS, a.as_bytes(), OLD).await.unwrap();
    let refused = e.vault.write_over(SETTINGS_FILE, b.as_bytes(), OLD + 1, super::vault::Over::Absent).await;
    assert!(refused.unwrap_err().to_string().contains(super::vault::CHANGED));
    let there = e.vault.find(SETTINGS_FILE).await.unwrap().unwrap();
    assert_eq!((there.path.as_str(), e.vault.read(&there).await.unwrap()), (OLD_SETTINGS, a.clone().into_bytes()));

    // found ignoring case, renamed in place: one document under the new spelling, the same content, and read
    e.refresh_index().await.unwrap();
    assert_eq!(e.spelling_of(SETTINGS_FILE).as_deref(), Some(OLD_SETTINGS));
    e.read_settings().await;
    let there = e.vault.find(OLD_SETTINGS).await.unwrap().unwrap();
    assert_eq!((there.id.clone(), there.path.as_str()), (e.vault.find(SETTINGS_FILE).await.unwrap().unwrap().id, SETTINGS_FILE));
    assert_eq!(e.vault.read(&there).await.unwrap(), a.as_bytes());
    assert!(e.exists(SETTINGS_FILE) && !e.exists(OLD_SETTINGS) && e.state.settings_respelled, "{:?}", e.index.keys().collect::<Vec<_>>());
    assert!(e.settings_known && e.settings.send.contains_key("Notes"));
    e.refresh_index().await.unwrap();
    assert!(e.exists(SETTINGS_FILE) && !e.exists(OLD_SETTINGS), "one name for one document: {:?}", e.index.keys().collect::<Vec<_>>());

    // a device writes the old spelling back (an older plugin): not fought, read under that spelling, and the web
    // ui's change goes to it too
    e.vault.write(OLD_SETTINGS, b.as_bytes(), OLD + 2).await.unwrap();
    e.refresh_index().await.unwrap();
    assert!(e.exists(OLD_SETTINGS) && !e.exists(SETTINGS_FILE), "{:?}", e.index.keys().collect::<Vec<_>>());
    e.read_settings().await;
    assert!(e.exists(OLD_SETTINGS) && e.settings.send.contains_key("Work"), "{:?}", e.settings.send);
    let mut s = e.settings.clone();
    s.paused = true;
    e.write_settings(s).await.unwrap();
    assert!(e.exists(OLD_SETTINGS) && !e.exists(SETTINGS_FILE));

    // the status under the old spelling is renamed with the next write
    e.vault.write(OLD_STATUS, b"{}", OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    e.write_status().await;
    assert!(e.exists(STATUS_FILE) && !e.exists(OLD_STATUS) && e.state.status_respelled);
    assert_eq!(e.vault.find(OLD_STATUS).await.unwrap().unwrap().path, STATUS_FILE);
    // a device uploads its copy under the old spelling again: the next status goes there, not renamed back, so the
    // server and the device never rename it back and forth
    e.vault.write(OLD_STATUS, b"{}", OLD + 1).await.unwrap();
    e.refresh_index().await.unwrap();
    e.settings.paused = !e.settings.paused;
    e.write_status().await;
    assert!(e.exists(OLD_STATUS) && !e.exists(STATUS_FILE), "{:?}", e.index.keys().collect::<Vec<_>>());
    let there = e.vault.find(STATUS_FILE).await.unwrap().unwrap();
    assert_eq!(there.path, OLD_STATUS);
    assert_ne!(e.vault.read(&there).await.unwrap(), b"{}", "the status was written");
}

#[tokio::test]
async fn the_settings_file_moves_to_its_new_spelling_where_case_is_kept() {
    let (_dir, mut e) = renaming_engine(true, "dave").await;
    let a = serde_json::json!({"send": {"Notes": true}}).to_string();
    let b = serde_json::json!({"send": {"Work": true}}).to_string();
    async fn clear(e: &mut Engine) {
        e.refresh_index().await.unwrap();
        for f in [SETTINGS_FILE, OLD_SETTINGS, SETTINGS_KEPT] {
            if e.exists(f) {
                e.delete(f).await.unwrap();
            }
        }
        e.refresh_index().await.unwrap();
    }

    // only the old spelling: written under the new one, read back, then the old one removed
    e.vault.write(OLD_SETTINGS, a.as_bytes(), OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    e.read_settings().await;
    assert!(e.exists(SETTINGS_FILE) && !e.exists(OLD_SETTINGS) && !e.exists(SETTINGS_KEPT), "{:?} {:?}", e.index.keys().collect::<Vec<_>>(), e.log);
    assert_eq!(e.read_text(SETTINGS_FILE).await.unwrap(), a);
    assert!(e.settings.send.contains_key("Notes"));
    // only the new one: nothing moves
    e.read_settings().await;
    assert!(e.exists(SETTINGS_FILE) && !e.exists(OLD_SETTINGS) && !e.exists(SETTINGS_KEPT));

    // both the same (a move cut off after its write): the old one goes, nothing is kept
    clear(&mut e).await;
    e.vault.write(OLD_SETTINGS, a.as_bytes(), OLD).await.unwrap();
    e.vault.write(SETTINGS_FILE, a.as_bytes(), OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    e.read_settings().await;
    assert!(e.exists(SETTINGS_FILE) && !e.exists(OLD_SETTINGS) && !e.exists(SETTINGS_KEPT));

    // both different, the old one newer: it wins, the other is kept once
    clear(&mut e).await;
    e.vault.write(SETTINGS_FILE, a.as_bytes(), OLD).await.unwrap();
    e.vault.write(OLD_SETTINGS, b.as_bytes(), OLD + 60_000).await.unwrap();
    e.refresh_index().await.unwrap();
    e.read_settings().await;
    assert!(!e.exists(OLD_SETTINGS));
    assert_eq!((e.read_text(SETTINGS_FILE).await.unwrap(), e.read_text(SETTINGS_KEPT).await.unwrap()), (b.clone(), a.clone()));
    assert!(e.settings.send.contains_key("Work"));

    // both different, the new one newer: it stays, the old one is kept
    clear(&mut e).await;
    e.vault.write(OLD_SETTINGS, b.as_bytes(), OLD).await.unwrap();
    e.vault.write(SETTINGS_FILE, a.as_bytes(), OLD + 60_000).await.unwrap();
    e.refresh_index().await.unwrap();
    e.read_settings().await;
    assert!(!e.exists(OLD_SETTINGS));
    assert_eq!((e.read_text(SETTINGS_FILE).await.unwrap(), e.read_text(SETTINGS_KEPT).await.unwrap()), (a.clone(), b.clone()));
    // a second differing pair: kept under the next name, the first kept copy is not written over
    let c = serde_json::json!({"send": {"Other": true}}).to_string();
    e.vault.write(OLD_SETTINGS, c.as_bytes(), OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    e.read_settings().await;
    let second = format!("{SETTINGS_KEPT}.2");
    assert!(!e.exists(OLD_SETTINGS));
    assert_eq!((e.read_text(SETTINGS_KEPT).await.unwrap(), e.read_text(&second).await.unwrap()), (b.clone(), c.clone()));
    if e.exists(&second) {
        e.delete(&second).await.unwrap();
    }

    // an old file that is not settings, alone: left as it is
    clear(&mut e).await;
    e.vault.write(OLD_SETTINGS, b"not settings", OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    e.read_settings().await;
    assert!(e.exists(OLD_SETTINGS) && !e.exists(SETTINGS_FILE) && !e.exists(SETTINGS_KEPT));
    assert_eq!(e.read(OLD_SETTINGS).await.unwrap(), b"not settings");
    // ... and beside a new one, even an older new one: the new one is the settings, the old one is kept
    e.vault.write(SETTINGS_FILE, a.as_bytes(), OLD - 60_000).await.unwrap();
    e.refresh_index().await.unwrap();
    e.read_settings().await;
    assert!(!e.exists(OLD_SETTINGS));
    assert_eq!(e.read(SETTINGS_KEPT).await.unwrap(), b"not settings");
    assert_eq!(e.read_text(SETTINGS_FILE).await.unwrap(), a);

    // the status under the old spelling, another file here: removed once the new one is written
    e.vault.write(OLD_STATUS, b"{}", OLD).await.unwrap();
    e.refresh_index().await.unwrap();
    e.write_status().await;
    assert!(e.exists(STATUS_FILE) && !e.exists(OLD_STATUS));
}

/// The heartbeat goes on once a pace between passes while the sync is healthy, and stops while a failure stands.
#[tokio::test(flavor = "multi_thread")]
async fn the_heartbeat_beats_between_passes_and_stops_on_a_failure() {
    use std::sync::atomic::Ordering;
    let url = match std::env::var("RM_TEST_COUCHDB") {
        Ok(url) => url,
        Err(_) => super::fakecouch::start().await,
    };
    let user = std::env::var("RM_TEST_COUCHDB_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("RM_TEST_COUCHDB_PASSWORD").unwrap_or_else(|_| "admin".into());
    let db = new_db(&url, &user, &pass).await;
    let link = Link { couchdb_uri: url, couchdb_user: user, couchdb_password: pass, couchdb_dbname: db, ..Default::default() };
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = crate::config::Config::for_tests();
    cfg.data_dir = dir.path().to_path_buf();
    let app = crate::api::App::new(Arc::new(cfg)).unwrap();
    let uid = "beat";
    app.st.register_user(&crate::user::User::new(uid, "pw").unwrap()).unwrap();
    app.st.create_empty_root(uid).unwrap();
    let (monitor, hits) = crate::integrations::heartbeat::tests::monitor(200).await;
    app.obsidian.save_config(uid, &super::Config { link, token_sha256: String::new(), heartbeat: monitor }).unwrap();
    app.obsidian.launch(uid);
    let r = app.obsidian.runner(uid).unwrap();
    r.beat.set_every(std::time::Duration::from_millis(300));
    for _ in 0..200 {
        if hits.load(Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(r.healthy(), "a pass went through");
    let first = hits.load(Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert!(hits.load(Ordering::SeqCst) >= first + 3, "beats between passes, which come every two minutes at most");
    *r.error.lock() = Some("the vault cannot be reached".into());
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    let stopped = hits.load(Ordering::SeqCst);
    tokio::time::sleep(std::time::Duration::from_millis(900)).await;
    assert_eq!(hits.load(Ordering::SeqCst), stopped, "no beat while a failure stands");
    app.obsidian.stop(uid);
}
