//! An OS image downloaded by the server on the owner's press, from reMarkable's two public hosts only: the list of
//! images from its storage bucket, the image itself from its download host. Over https, with their addresses checked
//! as public and no redirect followed. An image is offered only with the checksum the listing gives for it (S3's
//! ETag), and a download whose bytes do not give that checksum is removed before anything is offered for install.
//! A download sends nothing to the tablet: the checked image is kept as the tablet's ready image until the owner's own
//! press installs it, through the same checks and install as an uploaded one, whose updater checks reMarkable's
//! signature.

use super::os::{image_version, older, LARGEST_IMAGE};
use super::{LinkError, Links};
use md5::{Digest, Md5};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// The host that lists reMarkable's images (an S3 bucket's listing).
pub const LIST_HOST: &str = "remarkable-software.s3.us-east-2.amazonaws.com";
/// The host the images are downloaded from.
pub const IMAGE_HOST: &str = "dlqathbgqp3nv.cloudfront.net";
/// The names of reMarkable's images in the listing.
const PREFIX: &str = "remarkable-production-image-";
/// Most pages of the listing read (1000 names each).
const PAGES: usize = 20;
/// How long the listing may take.
const LIST_TIME: Duration = Duration::from_secs(60);
/// How long a download may take.
const DOWNLOAD_TIME: Duration = Duration::from_secs(60 * 60);

/// An image the listing offers for the tablet.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub version: String,
    pub key: String,
    pub size: u64,
    /// The listing's checksum: the MD5 of the image, or of its parts' MD5s with "-N" for one uploaded in N parts.
    pub etag: String,
}

/// The sizes each part of an object S3 lists with `parts` parts may have: a whole number of MiB that makes exactly
/// that many parts, among the sizes upload tools use (8 MiB is the AWS CLI's, 16 MiB what reMarkable's images show)
/// and the smallest that fits; none when no size fits.
fn part_sizes(size: u64, parts: u64) -> Vec<u64> {
    const MIB: u64 = 1 << 20;
    if parts == 0 || size == 0 {
        return Vec::new();
    }
    let smallest = size.div_ceil(parts).div_ceil(MIB) * MIB;
    let mut out: Vec<u64> = [8, 16, 32, 64, 128].iter().map(|m| m * MIB).chain([smallest]).filter(|&each| (parts - 1) * each < size && size <= parts * each).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A listing's ETag as `(md5 hex, parts)`, parts 0 for a plain MD5; none when it is neither.
fn etag_form(etag: &str) -> Option<(&str, u64)> {
    let e = etag.trim().trim_matches('"');
    let (hex, parts) = match e.split_once('-') {
        Some((h, n)) => (h, n.parse::<u64>().ok().filter(|n| (1..=10_000).contains(n))?),
        None => (e, 0),
    };
    (hex.len() == 32 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then_some((hex, parts))
}

/// One way of cutting the bytes into parts, and the MD5s of the parts so far.
struct Cut {
    each: u64,
    part: Md5,
    in_part: u64,
    digests: Vec<u8>,
}

/// The ETag of bytes given in pieces, as S3 makes it for an object of `size` bytes in `parts` parts: one MD5 of the
/// whole, or the MD5 of the parts' MD5s for each part size that fits.
struct Etag {
    whole: Md5,
    cuts: Vec<Cut>,
    parts: u64,
}

impl Etag {
    fn new(size: u64, parts: u64) -> Option<Self> {
        let cuts: Vec<Cut> = part_sizes(size, parts).into_iter().map(|each| Cut { each, part: Md5::new(), in_part: 0, digests: Vec::new() }).collect();
        (parts == 0 || !cuts.is_empty()).then_some(Etag { whole: Md5::new(), cuts, parts })
    }

    fn update(&mut self, data: &[u8]) {
        if self.parts == 0 {
            self.whole.update(data);
            return;
        }
        for cut in &mut self.cuts {
            let mut rest = data;
            while !rest.is_empty() {
                let take = ((cut.each - cut.in_part) as usize).min(rest.len());
                cut.part.update(&rest[..take]);
                cut.in_part += take as u64;
                rest = &rest[take..];
                if cut.in_part == cut.each {
                    cut.digests.extend_from_slice(&std::mem::take(&mut cut.part).finalize());
                    cut.in_part = 0;
                }
            }
        }
    }

    /// Whether the bytes give `etag`.
    fn matches(self, etag: &str) -> bool {
        let hex = |d: &[u8]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        if self.parts == 0 {
            return hex(&self.whole.finalize()) == etag;
        }
        self.cuts.into_iter().any(|mut cut| {
            if cut.in_part > 0 {
                cut.digests.extend_from_slice(&cut.part.finalize());
            }
            format!("{}-{}", hex(&Md5::digest(&cut.digests)), cut.digests.len() / 16) == etag
        })
    }
}

/// The text of each `<tag>` in an S3 listing, in order.
fn tags<'a>(xml: &'a str, tag: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        let Some(j) = after.find(&close) else { break };
        out.push(&after[..j]);
        rest = &after[j + close.len()..];
    }
    out
}

/// The images one page of the listing offers for `board`: reMarkable's own names for this model, newer than 3.22, of a
/// size the server takes; newest first.
pub fn offered(xml: &str, board: &str) -> Vec<Image> {
    let mut out: Vec<Image> = tags(xml, "Contents")
        .into_iter()
        .filter_map(|c| {
            let key = tags(c, "Key").first()?.trim().to_string();
            let size: u64 = tags(c, "Size").first()?.trim().parse().ok()?;
            let version = image_version(&key, board)?;
            // as reManager offers them: newer than 3.22 itself
            super::os::older("3.22.0.0", &version).then_some(())?;
            // only with a checksum the download can be checked against
            let etag = tags(c, "ETag").first()?.replace("&quot;", "\"").trim().trim_matches('"').to_string();
            let (_, parts) = etag_form(&etag)?;
            Etag::new(size, parts)?;
            (size > 0 && size <= LARGEST_IMAGE && key.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))).then_some(Image { version, key, size, etag })
        })
        .collect();
    newest_first(&mut out);
    out
}

/// Sorts images newest first, each name once.
fn newest_first(images: &mut Vec<Image>) {
    images.sort_by(|a, b| if older(&a.version, &b.version) { std::cmp::Ordering::Greater } else if older(&b.version, &a.version) { std::cmp::Ordering::Less } else { a.key.cmp(&b.key) });
    images.dedup_by(|a, b| a.key == b.key);
}

/// The listing's next page, when it says there is one.
fn next_token(xml: &str) -> Option<String> {
    let truncated = tags(xml, "IsTruncated").first().is_some_and(|t| t.trim() == "true");
    tags(xml, "NextContinuationToken").first().filter(|_| truncated).map(|t| t.trim().to_string())
}

/// The tests' stand-in for the two hosts: the listing and the image's bytes.
#[cfg(test)]
pub static FAKE: crate::sync::Mutex<Option<(String, Vec<u8>)>> = crate::sync::Mutex::new(None);

/// The images for `board`, read from the listing host now.
pub async fn list(board: &str) -> Result<Vec<Image>, LinkError> {
    #[cfg(test)]
    if let Some((xml, _)) = FAKE.lock().as_ref() {
        return Ok(offered(xml, board));
    }
    let http = crate::integrations::net::fixed_client(LIST_TIME).map_err(|e| LinkError::Failed(e.to_string()))?;
    let mut url = reqwest::Url::parse(&format!("https://{LIST_HOST}/")).map_err(|e| LinkError::Failed(e.to_string()))?;
    let mut token: Option<String> = None;
    let mut out = Vec::new();
    for _ in 0..PAGES {
        url.query_pairs_mut().clear().append_pair("list-type", "2").append_pair("prefix", PREFIX);
        if let Some(t) = &token {
            url.query_pairs_mut().append_pair("continuation-token", t);
        }
        let answer = http.get(url.clone()).send().await.map_err(|e| LinkError::Failed(format!("reMarkable's image list cannot be read: {}", e.without_url())))?;
        if !answer.status().is_success() {
            return Err(LinkError::Failed(format!("reMarkable's image list answered {}", answer.status())));
        }
        let xml = crate::integrations::net::text_capped(answer, crate::integrations::net::SMALL_REPLY).await.map_err(|e| LinkError::Failed(format!("reMarkable's image list cannot be read: {e}")))?;
        out.extend(offered(&xml, board));
        token = next_token(&xml);
        if token.is_none() {
            break;
        }
    }
    newest_first(&mut out);
    Ok(out)
}

/// The checksum of what arrived against the listing's: a file whose bytes do not give it is removed.
fn checked(image: &Image, sum: Etag, to: &Path) -> Result<(), LinkError> {
    if !sum.matches(&image.etag) {
        let _ = std::fs::remove_file(to);
        return Err(LinkError::Failed("the download's checksum is not the one reMarkable's list gives; nothing was sent to the tablet".into()));
    }
    Ok(())
}

/// Downloads `image` into `to`, at most its listed size, and checks its checksum; `bytes` follows it. A file that is
/// not whole, or not the listed one, is removed.
pub async fn fetch(image: &Image, to: &Path, bytes: &AtomicU64) -> Result<(), LinkError> {
    use futures::StreamExt;
    use tokio::io::AsyncWriteExt;
    let parts = etag_form(&image.etag).map(|(_, n)| n).ok_or_else(|| LinkError::Failed("the image has no checksum to check".into()))?;
    let mut sum = Etag::new(image.size, parts).ok_or_else(|| LinkError::Failed("the image's checksum cannot be checked".into()))?;
    #[cfg(test)]
    let fake = FAKE.lock().clone();
    #[cfg(test)]
    if let Some((_, data)) = fake {
        std::fs::write(to, &data).map_err(|e| LinkError::Failed(e.to_string()))?;
        if data == b"slow" {
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
        bytes.store(data.len() as u64, Ordering::Relaxed);
        sum.update(&data);
        return checked(image, sum, to);
    }
    let http = crate::integrations::net::fixed_client(DOWNLOAD_TIME).map_err(|e| LinkError::Failed(e.to_string()))?;
    let url = format!("https://{IMAGE_HOST}/{}", image.key);
    let got = async {
        let answer = http.get(&url).send().await.map_err(|e| format!("the download did not start: {}", e.without_url()))?;
        if !answer.status().is_success() {
            return Err(format!("the download answered {}", answer.status()));
        }
        if answer.content_length().is_some_and(|l| l != image.size) {
            return Err("the download is not the size the list says".to_string());
        }
        let mut file = tokio::fs::File::create(to).await.map_err(|e| e.to_string())?;
        super::restrict(to, 0o600);
        let mut stream = answer.bytes_stream();
        let mut seen = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("the download stopped: {}", e.without_url()))?;
            seen += chunk.len() as u64;
            if seen > image.size {
                return Err("the download is larger than the list says".to_string());
            }
            file.write_all(&chunk).await.map_err(|e| e.to_string())?;
            sum.update(&chunk);
            bytes.store(seen, Ordering::Relaxed);
        }
        file.flush().await.map_err(|e| e.to_string())?;
        if seen != image.size {
            return Err("the download ended before the whole image arrived".to_string());
        }
        Ok(())
    }
    .await;
    if let Err(e) = got {
        let _ = std::fs::remove_file(to);
        return Err(LinkError::Failed(format!("{e}; nothing was sent to the tablet")));
    }
    checked(image, sum, to)
}

/// The words the second confirmation of an older image (or of one whose running version is not known) must be.
pub fn confirmation(image: &Image, model: &str) -> String {
    format!("{} {} {}", image.version, model, IMAGE_HOST)
}

impl Links {
    /// The images reMarkable offers for this tablet's model, newest first, each with whether it needs the second
    /// confirmation and its words.
    pub async fn os_images(&self, device: &str) -> Result<Value, LinkError> {
        let info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
        let model = model_of(&info.board).ok_or_else(|| LinkError::Refused("this tablet's model is not known, so no image is offered".into()))?;
        {
            let downloads = self.downloads.lock();
            self.remove_downloads(device, downloads.get(device).map(|(p, _)| p.as_path()));
        }
        let images = list(&info.board).await?;
        let running = (!info.version.is_empty()).then_some(info.version.as_str());
        Ok(json!({
            "model": model,
            "host": IMAGE_HOST,
            "images": images.iter().map(|i| {
                let second = super::os::needs_downgrade(&i.version, running);
                json!({"version": i.version, "size": i.size, "older": second, "confirm": second.then(|| confirmation(i, &model))})
            }).collect::<Vec<_>>(),
        }))
    }

    /// reManager's one press: the image of `version` downloaded now (step 1 of 3), checked against the listing's
    /// checksum, sent to the tablet (step 2), which checks it whole and has its own updater write the slot that is not
    /// running (step 3). Nothing switches the next boot or restarts the tablet. `confirm` is the second confirmation's
    /// words, needed for an older image or when the running version is not known. Cancel stops it during steps 1 and
    /// 2, never once the tablet has the whole image. Only on the owner's confirmed press.
    pub async fn os_get_install(self: &Arc<Self>, device: &str, version: &str, confirm: &str) -> Result<String, LinkError> {
        let info = self.info(device).filter(|i| i.linked).ok_or(LinkError::NotLinked)?;
        let model = model_of(&info.board).ok_or_else(|| LinkError::Refused("this tablet's model is not known, so no image is installed".into()))?;
        let image = list(&info.board).await?.into_iter().find(|i| i.version == version).ok_or_else(|| LinkError::Refused(format!("reMarkable offers no {version} for this tablet")))?;
        let running = (!info.version.is_empty()).then_some(info.version.as_str());
        let downgrade = super::os::needs_downgrade(version, running);
        if downgrade && confirm != confirmation(&image, &model) {
            return Err(LinkError::Refused(format!("{version} is older than what the tablet runs, or that is not known: confirm {version} for {model} from {IMAGE_HOST} first")));
        }
        // the download does not hold the tablet, which it does not reach: the page reads the tablet meanwhile. One
        // install at a time, and none while another action holds the tablet
        if let Some(holder) = self.holder(device).filter(|h| !h.starts_with(super::READ)) {
            return Err(LinkError::HeldBy(holder));
        }
        let mut downloads = self.downloads.lock();
        if downloads.contains_key(device) || self.jobs.lock().get(device).is_some_and(|j| j.kind == "os-install" && j.ended.is_empty()) {
            return Err(LinkError::HeldBy("a software install".into()));
        }
        // what an earlier download left, cut off by a restart, goes first; then the room this one needs is there
        self.remove_downloads(device, None);
        let free = self.server_free();
        if free < image.size + (64 << 20) {
            return Err(LinkError::Refused(format!("the server has {} MB free and the image needs {} MB", free >> 20, (image.size >> 20) + 64)));
        }
        let to = self.download_path(device);
        let mut job = super::backup::Job::new("os-install");
        job.total = image.size;
        job.cancellable = true;
        (job.step, job.steps, job.step_name) = (1, 3, "download");
        let bytes = job.bytes.clone();
        self.jobs.lock().insert(device.to_string(), job);
        let (links, device_owned, path) = (self.clone(), device.to_string(), to.clone());
        let task = tokio::spawn(async move {
            let device = device_owned;
            let got = fetch(&image, &to, &bytes).await;
            tracing::info!(target: "audit", "tablet link: os-install of device {device}: {} {} from {IMAGE_HOST}", image.version, if got.is_ok() { "downloaded and checked" } else { "not downloaded" });
            if got.is_ok() {
                links.reads_done(&device).await;
            }
            let ended = match got {
                Ok(()) => match links.os_install_hold(&device, &image.key, to.clone(), downgrade) {
                    Ok((held, _)) => {
                        if let Some(j) = links.jobs.lock().get_mut(&device).filter(|j| Arc::ptr_eq(&j.bytes, &bytes)) {
                            (j.step, j.step_name) = (2, "send");
                        }
                        let sent = links.os_send(&device, &to, &bytes, (!downgrade).then(|| image.version.clone())).await;
                        drop(held);
                        sent
                    }
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            };
            links.downloads.lock().remove(&device);
            let _ = std::fs::remove_file(&to);
            links.os_install_ended(&device, &bytes, ended);
        });
        downloads.insert(device.to_string(), (path, task.abort_handle()));
        Ok(version.to_string())
    }

    /// Whether an OS image download runs for the tablet now.
    pub fn downloading(&self, device: &str) -> bool {
        self.downloads.lock().contains_key(device)
    }

    /// The install of an image from reMarkable stopped while it downloads or sends, and what it had removed. Once the
    /// tablet has the whole image, its updater writes the slot and nothing stops it.
    pub fn os_install_cancel(&self, device: &str) -> Result<(), LinkError> {
        // `downloads` before `jobs`, as an install takes them: the other order could stop both for good
        let mut downloads = self.downloads.lock();
        let mut jobs = self.jobs.lock();
        let Some(job) = jobs.get_mut(device).filter(|j| j.kind == "os-install" && j.ended.is_empty()) else {
            return Err(LinkError::Refused("no install runs".into()));
        };
        if !job.cancellable {
            return Err(LinkError::Refused("the tablet has the whole image and its updater writes the slot: that is not stopped".into()));
        }
        let Some((path, task)) = downloads.remove(device) else {
            return Err(LinkError::Refused("no install runs".into()));
        };
        drop(downloads);
        // the task's hold of the tablet goes with it; the tablet removes what it had of the image when the link drops
        task.abort();
        let _ = std::fs::remove_file(&path);
        (job.ended, job.cancellable) = ("cancelled".into(), false);
        drop(jobs);
        tracing::info!(target: "audit", "tablet link: os-install of device {device}: cancelled");
        Ok(())
    }

    /// Removes the downloads kept in the tablet's folder but `keep`, the one running: those a restart cut off, and a
    /// ready image an earlier server kept, with its note and the second name it sent it by.
    fn remove_downloads(&self, device: &str, keep: Option<&Path>) {
        for e in std::fs::read_dir(self.folder(device)).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let left = name.starts_with(".download-") || name.starts_with(".installing-") || name == ".os-ready.swu" || name == "os-ready.json";
            if left && keep != Some(e.path().as_path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// Where a download is kept until the install has it: in the tablet's folder, under a name of its own.
    fn download_path(&self, device: &str) -> PathBuf {
        let mut bytes = [0u8; 8];
        rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut bytes);
        self.folder(device).join(format!(".download-{}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()))
    }
}

/// The model's name in reMarkable's image names, from the tablet's board ("reMarkable Chiappa" is chiappa).
pub fn model_of(board: &str) -> Option<String> {
    let m = board.rsplit(' ').next()?.to_ascii_lowercase();
    (!m.is_empty() && m.bytes().all(|b| b.is_ascii_lowercase())).then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    // a made-up listing: the names follow reMarkable's pattern, the versions, sizes and checksums are invented; 3.91.0.2
    // for chiappa is the 12 bytes of "not an image", with their MD5; 3.93.0.1 has no checksum, and no part size fits
    // 3.94.0.1's
    const LISTING: &str = "<ListBucketResult><IsTruncated>true</IsTruncated>\
        <Contents><Key>remarkable-production-image-3.90.0.1-chiappa-public.swu</Key><ETag>&quot;00000000000000000000000000000000-24&quot;</ETag><Size>400000000</Size></Contents>\
        <Contents><Key>remarkable-production-image-3.91.0.2-chiappa-public.swu</Key><ETag>&quot;MD5&quot;</ETag><Size>12</Size></Contents>\
        <Contents><Key>remarkable-production-image-3.91.0.2-ferrari-public.swu</Key><ETag>&quot;00000000000000000000000000000000-26&quot;</ETag><Size>420000000</Size></Contents>\
        <Contents><Key>remarkable-production-image-3.22.0.0-chiappa-public.swu</Key><ETag>&quot;00000000000000000000000000000000&quot;</ETag><Size>300000000</Size></Contents>\
        <Contents><Key>remarkable-production-image-3.10.0.1-chiappa-public.swu</Key><ETag>&quot;00000000000000000000000000000000&quot;</ETag><Size>300000000</Size></Contents>\
        <Contents><Key>remarkable-production-image-3.92.0.1-chiappa-public.swu</Key><ETag>&quot;00000000000000000000000000000000&quot;</ETag><Size>99999999999</Size></Contents>\
        <Contents><Key>remarkable-production-image-3.93.0.1-chiappa-public.swu</Key><Size>400000000</Size></Contents>\
        <Contents><Key>remarkable-production-image-3.94.0.1-chiappa-public.swu</Key><ETag>&quot;00000000000000000000000000000000-1000&quot;</ETag><Size>400000000</Size></Contents>\
        <Contents><Key>other-3.95.0.1-chiappa-public.swu</Key><ETag>&quot;00000000000000000000000000000000&quot;</ETag><Size>1</Size></Contents>\
        <NextContinuationToken>CHANGE_ME</NextContinuationToken></ListBucketResult>";

    fn listing() -> String {
        let md5 = Md5::digest(b"not an image").iter().map(|b| format!("{b:02x}")).collect::<String>();
        LISTING.replace("MD5", &md5)
    }

    #[test]
    fn the_list_offers_this_model_s_recent_images_only() {
        let images = offered(&listing(), "reMarkable Chiappa");
        assert_eq!(images.iter().map(|i| i.version.as_str()).collect::<Vec<_>>(), ["3.91.0.2", "3.90.0.1"], "newest first; no other model, none of 3.22 or before, none too large, none without a checksum it can be checked against");
        assert_eq!(images[0].key, "remarkable-production-image-3.91.0.2-chiappa-public.swu");
        assert_eq!(next_token(LISTING).as_deref(), Some("CHANGE_ME"));
        assert_eq!(next_token("<IsTruncated>false</IsTruncated><NextContinuationToken>x</NextContinuationToken>"), None);
        assert!(offered(LISTING, "").is_empty());
        assert_eq!(model_of("reMarkable Ferrari").as_deref(), Some("ferrari"));
        assert_eq!(model_of(""), None);
    }

    /// The tests that set the stand-in, one at a time.
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    /// Waits for the tablet's install job to end, and gives how.
    async fn ended(links: &Links, device: &str) -> (String, String) {
        for _ in 0..100 {
            if let Some(j) = links.jobs.lock().get(device).filter(|j| !j.ended.is_empty()) {
                return (j.ended.clone(), j.error.clone());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the job did not end");
    }

    #[tokio::test]
    async fn one_press_downloads_checks_and_sends_and_an_older_image_is_confirmed() {
        let _one = SERIAL.lock().await;
        let data = tempfile::tempdir().unwrap();
        let links = Arc::new(Links::new(data.path()));
        let device = "00000000-0000-4000-8000-0000000000d1";
        let info = super::super::LinkInfo { linked: true, version: "3.91.0.2".into(), board: "reMarkable Chiappa".into(), ..Default::default() };
        std::fs::create_dir_all(links.folder(device)).unwrap();
        links.save(device, &info).unwrap();
        *FAKE.lock() = Some((listing(), b"not an image".to_vec()));
        let offered = links.os_images(device).await.unwrap();
        assert_eq!(offered["model"], "chiappa");
        assert_eq!(offered["images"][1]["older"], true);
        assert_eq!(offered["images"][1]["confirm"], format!("3.90.0.1 chiappa {IMAGE_HOST}"));
        assert_eq!(offered["images"][0]["older"], false);
        // an older one needs its second confirmation, word for word; a version not offered is refused
        assert!(matches!(links.os_get_install(device, "3.90.0.1", "").await, Err(LinkError::Refused(e)) if e.contains("older")));
        assert!(matches!(links.os_get_install(device, "3.90.0.1", "3.90.0.1 chiappa").await, Err(LinkError::Refused(_))));
        assert!(matches!(links.os_get_install(device, "3.99.0.1", "").await, Err(LinkError::Refused(_))));
        // downloaded and checked against the listing's checksum, then refused by the checks every image gets before a
        // byte of it is sent: the job says why, the tablet is not held, and nothing is left here
        links.os_get_install(device, "3.91.0.2", "").await.unwrap();
        let (how, why) = ended(&links, device).await;
        assert_eq!(how, "failed");
        assert!(why.contains("sw-description"), "{why}");
        assert!(links.holder(device).is_none() && !links.downloading(device));
        let left: Vec<_> = std::fs::read_dir(links.folder(device)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with(".download-")).collect();
        assert!(left.is_empty(), "{left:?}");
        // a download whose bytes are not the listing's is not sent at all
        *FAKE.lock() = Some((listing(), b"not an imagX".to_vec()));
        links.os_get_install(device, "3.91.0.2", "").await.unwrap();
        let (how, why) = ended(&links, device).await;
        assert!(how == "failed" && why.contains("checksum"), "{why}");
        *FAKE.lock() = None;
    }

    #[test]
    fn a_checksum_is_s3_s_etag_of_the_whole_or_of_its_parts() {
        // two parts of whole MiB: 3 MiB and 2 MiB, the parts' MD5s hashed again
        let data: Vec<u8> = (0..5u32 << 20).map(|i| (i % 251) as u8).collect();
        let (a, b) = data.split_at(3 << 20);
        let mut digests = Md5::digest(a).to_vec();
        digests.extend_from_slice(&Md5::digest(b));
        let want = format!("{}-2", Md5::digest(&digests).iter().map(|b| format!("{b:02x}")).collect::<String>());
        let mut sum = Etag::new(data.len() as u64, 2).unwrap();
        for piece in data.chunks(65_537) {
            sum.update(piece);
        }
        assert!(sum.matches(&want));
        let mut other = Etag::new(data.len() as u64, 2).unwrap();
        other.update(&data[1..]);
        assert!(!other.matches(&want), "other bytes do not give it");
        // reMarkable's sizes and part counts fit 16 MiB parts; a count that fits no size is refused
        assert!(part_sizes(207_329_792, 13).contains(&(16 << 20)));
        assert!(part_sizes(88_827_392, 6).contains(&(16 << 20)));
        assert!(part_sizes(400_000_000, 1000).is_empty() && Etag::new(400_000_000, 1000).is_none());
        assert!(part_sizes(10, 0).is_empty());
        assert_eq!(etag_form("\"d41d8cd98f00b204e9800998ecf8427e\""), Some(("d41d8cd98f00b204e9800998ecf8427e", 0)));
        assert_eq!(etag_form("d41d8cd98f00b204e9800998ecf8427e-0"), None);
        assert_eq!(etag_form("xyz"), None);
    }

    #[tokio::test]
    async fn a_download_whose_checksum_differs_is_removed() {
        let _one = SERIAL.lock().await;
        let data = tempfile::tempdir().unwrap();
        let to = data.path().join(".download-x");
        let image = Image { version: "3.91.0.2".into(), key: "k".into(), size: 12, etag: "00000000000000000000000000000000".into() };
        *FAKE.lock() = Some((String::new(), b"not an image".to_vec()));
        let e = fetch(&image, &to, &AtomicU64::new(0)).await.unwrap_err().to_string();
        *FAKE.lock() = None;
        assert!(e.contains("checksum") && !to.exists(), "{e}");
    }

    #[tokio::test]
    async fn one_install_at_a_time_with_room_for_it_and_cancelled_only_before_the_tablet_has_it() {
        let _one = SERIAL.lock().await;
        let data = tempfile::tempdir().unwrap();
        let links = Arc::new(Links::new(data.path()));
        let device = "00000000-0000-4000-8000-0000000000d2";
        let info = super::super::LinkInfo { linked: true, version: "3.91.0.2".into(), board: "reMarkable Chiappa".into(), ..Default::default() };
        std::fs::create_dir_all(links.folder(device)).unwrap();
        links.save(device, &info).unwrap();
        let left = |links: &Links| std::fs::read_dir(links.folder(device)).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with(".download-")).count();
        // what a restart cut off goes when the list is read
        std::fs::write(links.folder(device).join(".download-0011223344556677"), b"cut off").unwrap();
        *FAKE.lock() = Some((listing(), b"slow".to_vec()));
        links.os_images(device).await.unwrap();
        assert_eq!(left(&links), 0);
        // not without room for it
        *links.fake_free.lock() = vec![12 + (64 << 20) - 1];
        assert!(matches!(links.os_get_install(device, "3.91.0.2", "").await, Err(LinkError::Refused(e)) if e.contains("MB free")));
        *links.fake_free.lock() = vec![u64::MAX];
        assert!(matches!(links.os_install_cancel(device), Err(LinkError::Refused(_))), "nothing to cancel");
        links.os_get_install(device, "3.91.0.2", "").await.unwrap();
        assert!(links.downloading(device));
        {
            let jobs = links.jobs.lock();
            let j = jobs.get(device).unwrap();
            assert_eq!((j.kind, j.step, j.steps, j.step_name, j.cancellable), ("os-install", 1, 3, "download", true));
        }
        // a second install waits for it
        assert!(matches!(links.os_get_install(device, "3.91.0.2", "").await, Err(LinkError::HeldBy(_))));
        for _ in 0..50 {
            if left(&links) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(left(&links), 1);
        // once the tablet has the whole image, nothing stops the updater
        links.jobs.lock().get_mut(device).unwrap().cancellable = false;
        assert!(matches!(links.os_install_cancel(device), Err(LinkError::Refused(e)) if e.contains("not stopped")));
        assert!(links.downloading(device));
        // before that: stopped, removed, and said
        links.jobs.lock().get_mut(device).unwrap().cancellable = true;
        links.os_install_cancel(device).unwrap();
        assert!(!links.downloading(device));
        assert_eq!(left(&links), 0);
        assert_eq!(links.jobs.lock().get(device).unwrap().ended, "cancelled");
        assert!(matches!(links.os_install_cancel(device), Err(LinkError::Refused(_))));
        // an Install and a Cancel at the same moment, from two pages, take the locks in one order: neither stops the
        // other for good
        let pressed = async {
            for _ in 0..50 {
                let other = links.clone();
                let cancel = tokio::task::spawn_blocking(move || {
                    for _ in 0..200 {
                        let _ = other.os_install_cancel(device);
                    }
                });
                let _ = links.os_get_install(device, "3.91.0.2", "").await;
                cancel.await.unwrap();
                let _ = links.os_install_cancel(device);
            }
        };
        tokio::time::timeout(Duration::from_secs(60), pressed).await.expect("an Install and a Cancel at once do not lock each other out");
        // what an earlier server kept as a ready image goes at the start of the next one
        for name in [".os-ready.swu", "os-ready.json", ".installing-0011223344556677"] {
            std::fs::write(links.folder(device).join(name), b"left").unwrap();
        }
        links.os_images(device).await.unwrap();
        for name in [".os-ready.swu", "os-ready.json", ".installing-0011223344556677"] {
            assert!(!links.folder(device).join(name).exists(), "{name}");
        }
        *FAKE.lock() = None;
    }

    #[test]
    fn an_older_image_is_confirmed_by_its_version_model_and_host() {
        let image = Image { version: "3.90.0.1".into(), key: "k".into(), size: 1, etag: String::new() };
        assert_eq!(confirmation(&image, "chiappa"), format!("3.90.0.1 chiappa {IMAGE_HOST}"));
    }
}
