### Improved

- The converter on the tablet is [rmConverter](https://github.com/MaymiPR/rmConverter), a repository of its own. The
  image builds it at a pinned commit and refuses the build unless each file has its pinned sha256, and the tablet's
  page installs those files. Its files, unit and paths on the tablet stay the same, so a tablet that has it keeps
  running it.
