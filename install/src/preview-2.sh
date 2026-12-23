#!/bin/sh
# Show what moving to phux 2.0 would do, without installing it. Served verbatim
# at https://phux.sh/preview-2; the last phux 1.x points there, so the address
# stays. Everything runs from the last line: a download cut short runs nothing.
main() {
  echo 'phux: phux 2.0 is not out yet. Nothing was downloaded or changed.' >&2
  exit 1
}
main "$@"
