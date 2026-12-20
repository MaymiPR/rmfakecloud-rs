### Fixed

- A state file that cannot be read is named in the log, in Needs you and in the server's health by the kind of fault
  and its line and column only, never by the value found there, which in a settings or link file can be a password
  or a token. A file refused on every request is logged once.
- A background loop that stopped on a panic is listed in Needs you with where it happened, not with the panic's
  words, and the words that reach the log are cut short.
- The S3 backup leaves out the data folder's lock file `rmfakecloud.lock`.
