### Fixed

- A tablet's backups are kept by their account's own key: a renamed account keeps them, and a new account under a
  name used before gets none. Backups kept before owners go on their own only to a server's one account; on a server
  with more, the administrator assigns them with `rmfakecloud-rs backups assign`.
- Only the account that started a backup or restore sees it running, its error, and cancels it.
- A file sent to the tablet is refused over 512 MB and an OS image over 2 GB as the body arrives, at once when its
  stated length is over.
