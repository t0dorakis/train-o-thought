#!/bin/sh
printf '%s\n' '{"ready":true}'
IFS= read -r request || exit 1
[ "$request" = '{"op":"score","text":"A\nCafé"}' ] || exit 1
printf '%s\n' '{"tokens":[[2,7,-1]]}'
IFS= read -r request || exit 0
printf '%s\n' 'malformed' '{"tokens":[[9,10,-9]]}'
