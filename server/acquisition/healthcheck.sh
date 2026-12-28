#!/bin/sh
set -eu
printf 'Authorization: Bearer %s\n' "$TOKEN" |
    curl --noproxy '*' -fsS --max-time 6 --header @- --header 'Connect-Protocol-Version: 1' \
        --json '{"action":"state","parametersJson":"{\"compact\":true}"}' \
        -o /dev/null http://127.0.0.1:8879/mymedia.subscriptions.v1.SubscriptionsService/Execute
