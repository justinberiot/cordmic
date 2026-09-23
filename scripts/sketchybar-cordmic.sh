#!/bin/sh
# Optional adapter. Run `watch ITEM /absolute/path/to/cordmic` once from your
# SketchyBar config; set the item's click_script to `click /path/to/cordmic`.
set -u

usage() {
  echo "Usage: $0 watch ITEM /absolute/path/to/cordmic | click /absolute/path/to/cordmic" >&2
  exit 2
}

case "${1:-}" in
  click)
    [ "$#" -eq 2 ] || usage
    "$2" toggle >/dev/null
    ;;
  watch)
    [ "$#" -eq 3 ] || usage
    item=$2
    binary=$3
    case "$binary" in /*) ;; *) usage ;; esac
    while :; do
      sketchybar --set "$item" icon='○' label='Discord disconnected'
      # watch emits an initial state followed by changes; EOF means the daemon
      # went away. Retry after launchd brings it back.
      "$binary" watch --json 2>/dev/null | while IFS= read -r event; do
        case "$event" in
          '{"muted":true}') sketchybar --set "$item" icon='●' label='Muted' ;;
          '{"muted":false}') sketchybar --set "$item" icon='○' label='Unmuted' ;;
        esac
      done
      sleep 2
    done
    ;;
  *) usage ;;
esac
