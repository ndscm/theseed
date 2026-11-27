#!/usr/bin/env bash
set -euxo pipefail
cd "$(git rev-parse --show-toplevel)"

target="${1}"

merge_script="$(dirname "${BASH_SOURCE[0]}")/bazel-lockfile-merge.jq"

conflicts="$(git checkout-index --stage=all --temp -- "${target}")"
tmp_files=()
for file in ${conflicts%%$'\t'*}; do
  if [ "${file}" != "." ]; then
    tmp_files+=("${file}")
  fi
done
trap 'rm -f "${tmp_files[@]}"' EXIT

# Nothing to merge.
if [ "${#tmp_files[@]}" -eq 0 ]; then
  exit 0
fi

inputs=("${tmp_files[@]}")
merged="$(mktemp)"
tmp_files+=("${merged}")
jq -s -f "${merge_script}" "${inputs[@]}" >"${merged}"
cat "${merged}" >"${target}"
git add "${target}"
