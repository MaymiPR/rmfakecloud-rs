### New

- The server keeps each tablet's timeline (`GET /ui/api/tablets/<device>/events`): its syncs with the documents they
  carried, backups and restores, installs, updates and removals, restarts, software changes, Link and Unlink, each
  with its cause in plain words. It keeps 90 days, and at most 1000 events, per tablet.
