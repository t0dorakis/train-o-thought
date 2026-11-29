#!/bin/sh
# Stands in for engine/diffuse_worker.py. The model directory argument is a log path.
log="$1"
echo start >> "$log"
printf '%s\n' '{"ready":true,"model":"dream-fixture"}'
while IFS= read -r request; do
  echo "$request" >> "$log"
  case $request in
    *'"cancel"'*) ;;
    *'"span":"slow'*)
      printf '%s\n' '{"alts":1,"tokens":2,"steps":2}' '{"alt":0,"step":1,"state":[1," b"]}'
      IFS= read -r next || exit 0
      echo "$next" >> "$log"
      printf '%s\n' '{"done":true,"cancelled":true}' ;;
    *'"span":"broken'*) printf '%s\n' 'not json' ;;
    *) printf '%s\n' '{"alts":1,"tokens":2,"steps":2}' '{"alt":0,"step":1,"state":[1," b"]}' \
         '{"alt":0,"step":2,"state":[" a b"]}' '{"alt":0,"text":" a b","keep":true}' \
         '{"done":true,"model":"dream-fixture","ms":1}' ;;
  esac
done
