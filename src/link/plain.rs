//! What a failure says to a person: one plain sentence with what failed and what to do, and the raw text the tablet
//! or the system gave, kept apart for a "Details" fold (the owner's decision on the UI review, M5). A failure that is
//! already a sentence of this server's stays as it is, with no details.

use super::LinkError;

/// The next step when nothing more precise is known.
const AGAIN: &str = "Try again; if it fails again, restart the tablet.";

/// What each action of the link does, in words: `(kind, done, doing, cause)`. The timeline and the failures share it.
pub fn action(name: &str) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    Some(match name {
        "install-patches" => ("install", "Patches installed", "Installing the patches", "You installed the cloud patches. They load when the reMarkable UI restarts."),
        "restart" => ("restart", "reMarkable UI restarted", "Restarting the reMarkable UI", "You restarted it from this page."),
        "pair" => ("link", "Paired with this server", "Pairing", "You paired the tablet; the reMarkable UI restarted with the cloud proxy and the patches."),
        "reapply" => ("install", "Cloud connection set up again", "Setting up the cloud connection again", "You set up the cloud proxy again; it restarted the reMarkable UI when its settings changed."),
        "install-tripletap" => ("install", "rmTripletap installed", "Installing rmTripletap", "You installed it; it works at once, and the reMarkable UI kept running."),
        "remove-tripletap" => ("remove", "rmTripletap removed", "Removing rmTripletap", "You removed it; the reMarkable UI kept running."),
        "install-obsidian" => ("install", "rmObsidian installed", "Installing rmObsidian", "You installed it, with a new token for it."),
        "install-paprika" => ("install", "rmPaprika installed", "Installing rmPaprika", "You installed it, with a new token for it."),
        "updates-off" => ("update", "Automatic OS updates off", "Turning automatic OS updates off", "You turned them off; the tablet updates only when you say."),
        "updates-on" => ("update", "Automatic OS updates on", "Turning automatic OS updates on", "You turned them on again."),
        "repair-config" => ("install", "A client's settings written again", "Repairing a client's settings", "You repaired it, with a new token; the reMarkable UI restarted to load it."),
        "install-converter" => ("install", "rmConverter installed", "Installing rmConverter", "You installed it; the reMarkable UI restarted to start it."),
        "remove-converter" => ("remove", "rmConverter removed", "Removing rmConverter", "You removed it; the reMarkable UI restarted without it."),
        "stock-start" => ("restart", "reMarkable UI started without the mods", "Stopping the mods", "You stopped the mods until the next restart."),
        "rebuild-hashtable" => ("install", "Hashtable rebuilt", "Rebuilding the Hashtable", "You rebuilt it, so the patches find the reMarkable UI's files."),
        "sleep-screen" => ("update", "Sleep screen set", "Setting the sleep screen", "You chose a picture; the reMarkable UI restarted to show it."),
        "sleep-screen-reset" => ("update", "Sleep screen reset", "Resetting the sleep screen", "You put reMarkable's picture back."),
        "vellum-reenable" => ("install", "Mods turned on again", "Turning the mods on again", "You turned them on again after an OS update."),
        "vellum-uninstall" => ("remove", "Vellum removed", "Removing Vellum", "You removed it; the programs of the packages it installed went with it."),
        "vellum-install" => ("install", "Vellum installed", "Installing Vellum", "You set up mods; Vellum installed with its own installer."),
        "install-tailscale" => ("install", "Tailscale installed", "Installing Tailscale", "You installed this server's Tailscale, on the sign-in the tablet had."),
        "remove-tailscale" => ("remove", "Tailscale removed", "Removing Tailscale", "You removed it; the tablet left the tailnet, and its sign-in stays."),
        "vellum-uninstall-all" => ("remove", "Vellum and its mods removed", "Removing Vellum and its mods", "You removed them."),
        "unpair" => ("unlink", "Unpaired", "Unpairing", "You unpaired the tablet; it shows itself as not paired."),
        _ => return None,
    })
}

/// A failure as a person reads it: the sentence, and the raw text for Details (empty when there is none).
pub fn of(e: &LinkError) -> (String, String) {
    match e {
        LinkError::Failed(raw) => failed(raw),
        other => (other.to_string(), String::new()),
    }
}

/// A raw failure's sentence: the known reasons by what they start with, then anything of the form "what: what the
/// tablet said" as its first part and the next step. Plain text of this server's own stays as it is.
pub fn failed(raw: &str) -> (String, String) {
    let raw = raw.trim();
    let with = |s: String| (s, raw.to_string());
    if let Some(rest) = raw.strip_prefix("the tablet did not run ") {
        let command = rest.split([' ', ':']).next().unwrap_or_default();
        return with(match action(command) {
            Some((.., doing, _)) => format!("{doing} did not finish on the tablet. {AGAIN}"),
            None if command == "Vellum" => "Vellum did not finish on the tablet. Try again from Mods.".to_string(),
            None => format!("The tablet did not finish this step. {AGAIN}"),
        });
    }
    const KNOWN: &[(&str, &str)] = &[
        ("SSH: ", "The connection to the tablet broke. Wake the tablet, then try again."),
        ("this server stopped while it ran", "This server restarted while it ran. Look at the tablet, then try again."),
        ("an earlier Vellum action could not be taken back", "An earlier mods change could not be undone, so nothing ran. Restart the tablet, then try again."),
        ("the link ended before the tablet's Vellum action did", "The connection broke while Vellum ran; the tablet finishes by itself. Look at Mods again in a few minutes."),
        ("cannot keep the backup", "This server could not save the backup. Check its free disk space, then try again."),
        ("cannot keep what the tablet sends", "This server could not save what the tablet sent. Check its free disk space, then try again."),
        ("cannot keep the link", "This server could not save the tablet's link. Check its free disk space, then try again."),
        ("the tablet did not send its documents", "The tablet did not send its documents. Wake it, then try again."),
        ("the tablet's backup is not whole", "The backup arrived incomplete and was not kept. Try again."),
        ("the tablet did not finish the put back", "The restore did not finish on the tablet. Try again; your documents on the tablet are as they were."),
        ("the tablet did not put the backup back", "The restore did not finish on the tablet. Try again; your documents on the tablet are as they were."),
        ("the tablet did not take them back", "Undoing the restore did not finish on the tablet. Try again."),
        ("the tablet could not write the link's files", "The tablet could not save the link. Restart the tablet, then link it again."),
        ("the tablet did not take the new dispatcher", "The tablet could not take the new link. Restart the tablet, then link it again."),
        ("the tablet could not keep its files for putting back", "The tablet has no room to keep its files for undoing this, so nothing was written. Free some space, then try again."),
        ("the tablet did not read its settings", "The tablet did not read its settings. Try again."),
        ("the tablet did not change its settings", "The tablet did not change its settings. Try again."),
        ("the tablet did not list them", "The tablet did not list its backups. Try again."),
        ("reMarkable's image list", "reMarkable's list of OS versions cannot be read now. Try again later."),
        ("the tablet stopped sending", "The tablet stopped sending. Wake it, then try again."),
        ("the tablet stopped taking what is sent", "The tablet stopped taking what was sent. Wake it, then try again."),
    ];
    if let Some((_, said)) = KNOWN.iter().find(|(p, _)| raw.starts_with(p)) {
        return with(said.to_string());
    }
    match raw.split_once(": ") {
        Some((what, tail)) if !tail.trim().is_empty() && !what.is_empty() => with(format!("{} {AGAIN}", sentence(what))),
        _ => (sentence(raw), String::new()),
    }
}

/// One sentence, capitalised, with its full stop.
fn sentence(s: &str) -> String {
    let mut c = s.trim().chars();
    let mut out: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    if !out.ends_with(['.', '?', '!']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_output_becomes_one_plain_sentence_and_details() {
        // what the owner saw in the Log: a shell's complaint about a file path
        let raw = "the tablet did not run vellum-uninstall keep: cat: can't open '/home/root/.vellum/state/x': No such file or directory";
        let (said, details) = failed(raw);
        assert_eq!(said, "Removing Vellum did not finish on the tablet. Try again; if it fails again, restart the tablet.");
        assert_eq!(details, raw);
        assert!(!said.contains('/') && !said.contains("vellum-uninstall"));

        let (said, details) = failed("SSH: channel closed");
        assert_eq!((said.as_str(), details.as_str()), ("The connection to the tablet broke. Wake the tablet, then try again.", "SSH: channel closed"));
        let (said, _) = failed("the tablet did not run Vellum: apk: ERROR");
        assert_eq!(said, "Vellum did not finish on the tablet. Try again from Mods.");
        // an unknown "what: raw" keeps its first part
        let (said, details) = failed("the tablet could not do the thing: sh: 1: x: not found");
        assert_eq!(said, "The tablet could not do the thing. Try again; if it fails again, restart the tablet.");
        assert!(details.contains("not found"));
        // a sentence of this server's own stays, with no details
        assert_eq!(failed("the tablet did not answer within 30 seconds"), ("The tablet did not answer within 30 seconds.".to_string(), String::new()));
        // every other error is its own sentence already
        assert_eq!(of(&LinkError::Unreachable), (LinkError::Unreachable.to_string(), String::new()));
        assert_eq!(of(&LinkError::Failed(raw.into())).1, raw);
    }

    #[test]
    fn every_action_s_words_use_the_names_the_pages_use() {
        for name in ["install-patches", "restart", "stock-start", "rebuild-hashtable", "install-converter", "install-tripletap", "remove-tripletap", "updates-on"] {
            let (_, done, doing, cause) = action(name).unwrap();
            for text in [done, doing, cause] {
                assert!(!text.to_lowercase().contains("interface") && !text.contains("Triple-tap") && !text.contains("rm-convert"), "{name}: {text}");
            }
        }
    }
}
