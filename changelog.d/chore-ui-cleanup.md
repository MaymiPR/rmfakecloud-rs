### Improved

- The web ui loads faster: the PDF reader, the largest part of it, loads when a document is first opened, so a page
  downloads 181 kB instead of 316 kB (compressed).
- A web ui page in a background tab stops asking the server for passcode resets, the server's version and the
  Obsidian and Paprika status, and asks again when it comes back into view.
