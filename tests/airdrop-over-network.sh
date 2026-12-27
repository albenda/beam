#!/usr/bin/env bash
# Sends a file from one copy of Beam to another with the AirDrop protocol, over a network
# cable that exists only inside this computer. Needs root, Linux and IPv6.
#   sudo ./tests/airdrop-over-network.sh target/debug/beam-engine
set -euo pipefail
ENGINE="$(realpath "$1")"
DIR="$(mktemp -d)"
cd "$DIR"
PIDS=()
clean() {
  for p in "${PIDS[@]}"; do kill "$p" 2>/dev/null || true; done
  ip netns del beam-a 2>/dev/null || true
  ip netns del beam-b 2>/dev/null || true
  rm -rf "$DIR"
}
trap clean EXIT

ip netns add beam-a
ip netns add beam-b
ip link add eth-a netns beam-a type veth peer name eth-b netns beam-b
for n in a b; do
  ip -n beam-$n link set lo up
  ip -n beam-$n link set eth-$n up
done
sleep 3 # an address counts as ours only after nobody else claims it

for n in a b; do
  mkdir -p $n/config $n/downloads
  echo "{\"device_name\": \"Box $n\"}" > $n/config/config.json
  # Different discovery ports: only AirDrop is left for them to find each other.
  BEAM_CONFIG_DIR="$DIR/$n/config" BEAM_DOWNLOADS="$DIR/$n/downloads" \
    BEAM_DISCOVERY_PORT="$([[ $n == a ]] && echo 41001 || echo 41002)" \
    ip netns exec beam-$n "$ENGINE" --headless > $n/log 2>&1 &
  PIDS+=($!)
done

field() { python3 -c "import json,sys; print(json.load(sys.stdin)$1)"; }
ask() {
  local n=$1 path=$2
  shift 2
  local port cookie
  port="$(field "['port']" < $n/config/session.json)"
  cookie="$(field "['cookie']" < $n/config/session.json)"
  ip netns exec beam-$n curl -fsS -H "Cookie: $cookie" "$@" "http://127.0.0.1:$port$path"
}
wait_for() {
  for _ in $(seq 40); do
    if VALUE="$(ask "$1" /api/state 2>/dev/null | field "$2" 2>/dev/null)"; then return; fi
    sleep 0.5
  done
  echo "Waited too long for $1: $2"
  cat a/log b/log
  ask "$1" /api/state
  exit 1
}

head -c 5000000 /dev/urandom > photo.jpg
wait_for a "['peers'][0]['id']"
ask a /api/action -d "{\"action\":\"send\",\"peer_id\":\"$VALUE\",\"paths\":[\"$DIR/photo.jpg\"]}"
wait_for b "['incoming'][0]['id']"
ask b /api/action -d "{\"action\":\"answer_incoming\",\"id\":\"$VALUE\",\"accept\":true}"
for _ in $(seq 40); do
  if cmp -s photo.jpg b/downloads/photo.jpg; then
    echo
    echo "The file arrived whole."
    exit 0
  fi
  sleep 0.5
done
cat a/log b/log
exit 1
