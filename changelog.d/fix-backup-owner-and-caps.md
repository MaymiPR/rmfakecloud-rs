### Fixed

- A tablet's backups are the account's that made or loaded them: another account, even with a tablet paired under
  the same device id, does not see, download, restore or delete them. After a reset, a backup of the tablet before
  is listed with a note and restored after a second confirmation.
- **Load a backup**, a file sent to the tablet and an OS image stop when the server's disk falls below its floor of
  free space, and a loaded backup is at most 64 GB.
- **Back up now** keeps the server's floor of free disk space before and while the tablet sends, takes no more
  than the tablet's storage holds (64 GB at most), and checks the backup without writing a second copy.
