### Improved

- **`tablet/firmware.txt`** lists, for the supported reMarkable software (3.29), each interface patch the server
  ships with its sha256 and the files it changes; a unit test fails when a patch is missing from it, a sum differs or
  `SUPPORTED` names a version without an entry. **docs/remarkable/firmware-update.md** says what to do when reMarkable
  ships a new version, and what has never been seen after a real update.
