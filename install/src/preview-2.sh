#!/bin/sh
# Says how to get phux 2.0, and changes nothing. Served verbatim
# at https://phux.sh/preview-2; the last phux 1.x points there, so the address
# stays. Everything runs from the last line: a download cut short runs nothing.
main() {
  # shellcheck disable=SC2016 # the backquotes are words
  echo 'phux: phux 2.0 is out, and `phux update` installs it. Nothing was downloaded or changed.' >&2
  exit 1
}
main "$@"
