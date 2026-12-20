### New

- **S3 backup** holds the whole data folder when `RM_S3_PASSPHRASE` is set: the database, the signing key, the
  profiles, the tablets' links, keys and backups, the queue, the mods' settings and the Obsidian and Paprika state,
  encrypted with age before they leave the server. A restore with `s3pull` checks every file against the backup's
  manifest and gives a server that starts as it was.

### Fixed

- **S3 backup** no longer says it copies every file when it copies only the documents and the profiles: without a
  passphrase the documents say what it leaves out.
