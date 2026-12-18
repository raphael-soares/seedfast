#!/usr/bin/env bash
# Records the qBittorrent Web API responses the tests replay, from a throwaway
# engine with its own profile. QBT_BIN picks the binary (default
# qbittorrent-nox); the engine needs no network beyond loopback.
#
# Each response lands in fixtures/qbt-5.2/<name>.<json|txt>, and its HTTP
# status in status.tsv. The profile path reads /srv/qbt. On 5.2.4:
# - a good login answers 204 with an empty body and sets a QBT_SID_<port> cookie;
# - a wrong password answers 401 "Unauthorized" (auth_login_bad_*);
# - too many wrong passwords ban the address: 403 with a sentence (auth_login_banned);
# - a call without a valid SID answers 403 "Forbidden" (version_no_cookie);
# - torrents/add answers 200 with JSON counts, and 409 "Conflict" when nothing
#   was added: a duplicate or an invalid link (add_duplicate_*, add_bad_magnet).
# - torrents/editTracker takes url and newUrl (origUrl answers 400).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
out=$here/fixtures/qbt-5.2
bin=${QBT_BIN:-qbittorrent-nox}
user=admin
pass=fixture-password
bbb='magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&dn=Big+Buck+Bunny'
bbb_hash=dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c

tmp=$(mktemp -d)
pid=
cleanup() {
    [[ -n $pid ]] && kill "$pid" 2>/dev/null && wait "$pid" 2>/dev/null
    rm -rf "$tmp"
}
trap cleanup EXIT

free_port() { python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }
web=$(free_port)
peer=$(free_port)
base=http://127.0.0.1:$web

hash=$(python3 - "$pass" <<'EOF'
import base64, hashlib, os, sys
salt = os.urandom(16)
key = hashlib.pbkdf2_hmac("sha512", sys.argv[1].encode(), salt, 100000, 64)
print(base64.b64encode(salt).decode() + ":" + base64.b64encode(key).decode())
EOF
)

mkdir -p "$tmp/qBittorrent/config" "$tmp/downloads" "$tmp/data/sample/sub"
cat >"$tmp/qBittorrent/config/qBittorrent.conf" <<EOF
[LegalNotice]
Accepted=true

[BitTorrent]
Session\DefaultSavePath=$tmp/downloads
Session\Port=$peer
Session\DHTEnabled=false
Session\LSDEnabled=false
Session\PeXEnabled=false

[Preferences]
WebUI\Port=$web
WebUI\Address=127.0.0.1
WebUI\Username=$user
WebUI\Password_PBKDF2="@ByteArray($hash)"
WebUI\LocalHostAuth=true
WebUI\MaxAuthenticationFailCount=3
WebUI\BanDuration=60
EOF

python3 -c 'import sys; sys.stdout.write(("seedfast\n" * 40000)[:300000])' >"$tmp/data/sample/movie.bin"
printf 'subtitles\n' >"$tmp/data/sample/sub/movie.srt"

"$bin" --profile="$tmp" --confirm-legal-notice >"$tmp/engine.log" 2>&1 &
pid=$!
for _ in $(seq 100); do
    curl -fs -o /dev/null "$base/" && break
    sleep 0.1
done

rm -rf "$out"
mkdir -p "$out"
printf 'name\tstatus\n' >"$out/status.tsv"
jar=$tmp/cookies

# rec <name> <path> [curl args]: records the body and status of one call.
rec() {
    local name=$1 path=$2 body status ext
    shift 2
    body=$tmp/body
    status=$(curl -s -o "$body" -w '%{http_code}' -b "$jar" -c "$jar" \
        -H "Referer: $base" "$@" "$base/api/v2/$path")
    if jq -e . "$body" >/dev/null 2>&1; then
        ext=json
        jq -S . "$body" >"$out/$name.$ext"
    else
        ext=txt
        cp "$body" "$out/$name.$ext"
    fi
    printf '%s\t%s\n' "$name" "$status" >>"$out/status.tsv"
}

rec version_no_cookie app/version
rec auth_login_good auth/login --data-urlencode "username=$user" --data-urlencode "password=$pass"
awk '!/^#/ || /^#HttpOnly_/ { if (NF == 7) print $6 }' "$jar" >"$out/cookie_name.txt"
rec app_version app/version
rec webapi_version app/webapiVersion
rec maindata_empty 'sync/maindata?rid=0'
rid=$(jq .rid "$out/maindata_empty.json")

rec create_category_movies torrents/createCategory --data-urlencode category=Movies --data-urlencode "savePath=$tmp/downloads/Movies"
rec create_category_switch torrents/createCategory --data-urlencode category=Games/Switch --data-urlencode "savePath=$tmp/downloads/Games/Switch"
rec create_tags torrents/createTags --data-urlencode 'tags=library,stalled'

rec creator_add torrentcreator/addTask --data-urlencode "sourcePath=$tmp/data/sample" \
    --data-urlencode startSeeding=true --data-urlencode "torrentFilePath=$tmp/sample.torrent" \
    --data-urlencode format=v1 --data-urlencode trackers=http://127.0.0.1:1/announce
task=$(jq -r .taskID "$out/creator_add.json")
for _ in $(seq 100); do
    curl -s -b "$jar" -H "Referer: $base" "$base/api/v2/torrentcreator/status?taskID=$task" |
        jq -e '.[0].status == "Finished"' >/dev/null && break
    sleep 0.1
done
sleep 1

rec add_magnet_stopped torrents/add --form "urls=$bbb" --form category=Movies \
    --form stopCondition=MetadataReceived --form tags=library
sleep 2
rec maindata_incremental "sync/maindata?rid=$rid"
rec maindata_full 'sync/maindata?rid=0'
rec torrents_info torrents/info

sample=$(jq -r --arg b "$bbb_hash" '[.[] | select(.hash != $b)][0].hash' "$out/torrents_info.json")
rec set_category torrents/setCategory --data-urlencode "hashes=$sample" --data-urlencode category=Games/Switch
rec properties "torrents/properties?hash=$sample"
rec files "torrents/files?hash=$sample"
rec trackers "torrents/trackers?hash=$sample"
rec peers "sync/torrentPeers?hash=$sample&rid=0"
rec piece_states "torrents/pieceStates?hash=$sample"
rec files_magnet_pending "torrents/files?hash=$bbb_hash"
rec action_stop torrents/stop --data-urlencode "hashes=$sample"
rec action_start torrents/start --data-urlencode hashes=all
rec action_force_start torrents/setForceStart --data-urlencode "hashes=$sample" --data-urlencode value=true
rec action_recheck torrents/recheck --data-urlencode "hashes=$sample"
rec action_reannounce torrents/reannounce --data-urlencode "hashes=$sample"
rec action_add_tags torrents/addTags --data-urlencode "hashes=$sample" --data-urlencode tags=library,stalled
rec action_remove_tags torrents/removeTags --data-urlencode "hashes=$sample" --data-urlencode tags=stalled
rec action_file_prio torrents/filePrio --data-urlencode "hash=$sample" --data-urlencode 'id=0|1' --data-urlencode priority=6
rec action_add_trackers torrents/addTrackers --data-urlencode "hash=$sample" \
    --data-urlencode $'urls=http://127.0.0.1:2/announce\nhttp://127.0.0.1:3/announce'
rec action_edit_tracker torrents/editTracker --data-urlencode "hash=$sample" \
    --data-urlencode url=http://127.0.0.1:2/announce --data-urlencode newUrl=http://127.0.0.1:4/announce
rec action_remove_trackers torrents/removeTrackers --data-urlencode "hash=$sample" \
    --data-urlencode 'urls=http://127.0.0.1:3/announce|http://127.0.0.1:4/announce'
rec trackers_after_edit "torrents/trackers?hash=$sample"
rec action_set_location torrents/setLocation --data-urlencode "hashes=$bbb_hash" --data-urlencode "location=$tmp/downloads/moved"
rec action_toggle_alt transfer/toggleSpeedLimitsMode -X POST
rec action_set_dl_limit transfer/setDownloadLimit --data-urlencode limit=1048576
rec action_set_ul_limit transfer/setUploadLimit --data-urlencode limit=0
rec transfer_after_limits transfer/info
rec add_duplicate_file torrents/add --form "torrents=@$tmp/sample.torrent"
rec add_duplicate_magnet torrents/add --form "urls=$bbb"
rec add_bad_magnet torrents/add --form 'urls=magnet:?xt=urn:btih:nothex'
rec transfer_info transfer/info
rec log_main 'log/main?last_known_id=-1'
rec unknown_hash 'torrents/properties?hash=0000000000000000000000000000000000000000'

rec action_delete torrents/delete --data-urlencode "hashes=$bbb_hash" --data-urlencode deleteFiles=false
rec auth_logout auth/logout -X POST
for i in 1 2 3; do
    rec "auth_login_bad_$i" auth/login --data-urlencode "username=$user" --data-urlencode password=wrong
done
rec auth_login_banned auth/login --data-urlencode "username=$user" --data-urlencode "password=$pass"

cp "$tmp/sample.torrent" "$out/sample.torrent"
find "$out" -type f \( -name "*.json" -o -name "*.txt" \) -exec sed -i "s#$tmp#/srv/qbt#g" {} +
cat "$out/status.tsv"
