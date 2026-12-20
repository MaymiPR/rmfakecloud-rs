### Fixed

- The S3 backup leaves out the server's lock file (`rmfakecloud.lock`), and a restore never writes one.
- A restore without a passphrase no longer reports a library's newer root as failed; it writes the root of the last
  manifest.
- A manifest no longer lists the older checksum of a file whose new copy is on its way to the bucket.
