### Fixed

- The tablet link's work files a stopped server left (transfers, a backup's part and check, a restore's stream) are
  removed at start, and a request dropped while its upload or download comes leaves none.
- A backup recorded by an account's name goes, at start, only to an account of that name made before the record,
  never to one made again under the name since, and on a server of one account it waits for `backups assign` too.
