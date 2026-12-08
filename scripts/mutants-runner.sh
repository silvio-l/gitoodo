#!/usr/bin/env bash
# Cargo runner for the mutation suite. Integration binaries run every test.
set -eu
case "${1##*/}" in
  gitoodo_core-*)
    exec "$@" property_tests answer:: question logging::redact forge::http \
      orchestration::tests orchestration::dep_graph orchestration::umbrella \
      orchestration::dependencies orchestration::split \
      orchestration::dispatch::lease orchestration::dispatch::merge
    ;;
  *) exec "$@" ;;
esac
