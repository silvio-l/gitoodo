#!/bin/sh
set -eu
umask 077
export GITOODO_TEST_FAKE_KEYCHAIN=1
: "${GITOODO_TEST_PROFILE:?missing isolated profile}"
export GITOODO_CONFIG_DIR="$GITOODO_TEST_PROFILE/config"
export GITOODO_STATE_DIR="$GITOODO_TEST_PROFILE/state"
export GITOODO_LOG_DIR="$GITOODO_TEST_PROFILE/logs"
export GITOODO_BIN_DIR="$GITOODO_TEST_PROFILE/bin"
mkdir -p "$GITOODO_CONFIG_DIR" "$GITOODO_STATE_DIR" "$GITOODO_LOG_DIR" "$GITOODO_BIN_DIR"
node --input-type=module <<'JS'
import { writeFileSync } from "node:fs";
import { join } from "node:path";
const account = JSON.parse(process.env.GITOODO_TEST_ACCOUNT);
writeFileSync(join(process.env.GITOODO_CONFIG_DIR, "settings.json"),
  JSON.stringify({ schema_version: 3, accounts: [account] }));
JS
cp target/debug/gitoodo "$GITOODO_BIN_DIR/"
"$GITOODO_BIN_DIR/gitoodo" classifier &
"$GITOODO_BIN_DIR/gitoodo" dispatcher &
exec "target/debug/bundle/macos/Gitoodo Test.app/Contents/MacOS/gitoodo-app"
