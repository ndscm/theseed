#!/usr/bin/env bash
set -euxo pipefail

TMP_REPO="$(mktemp -d /tmp/git-conflict.XXXXXX)"
cd "${TMP_REPO}"

git init --initial-branch=main
git config user.name "Test"
git config user.email "test@ndscm.com"

cat >main.cc <<EOF
#include <iostream>

int main() {
  ::std::cout << "init" << ::std::endl;
  return 0;
}
EOF
git add main.cc
git commit -m "init"

cat >main.cc <<EOF
#include <iostream>

int main() {
  ::std::cout << "init" << ::std::endl;
  ::std::cout << "merge-base" << ::std::endl;
  return 0;
}
EOF
git add main.cc
git commit -m "merge-base"

cat >main.cc <<EOF
#include <iostream>

int main() {
  ::std::cout << "init" << ::std::endl;
  ::std::cout << "merge-base" << ::std::endl;
  ::std::cout << "onto-base" << ::std::endl;
  return 0;
}
EOF
git add main.cc
git commit -m "onto-base"

cat >main.cc <<EOF
#include <iostream>

int main() {
  ::std::cout << "init" << ::std::endl;
  ::std::cout << "merge-base" << ::std::endl;
  ::std::cout << "onto-base" << ::std::endl;
  ::std::cout << "onto" << ::std::endl;
  return 0;
}
EOF
git add main.cc
git commit -m "onto"

git checkout -b dev main^^

cat >main.cc <<EOF
#include <iostream>

int main() {
  ::std::cout << "init" << ::std::endl;
  ::std::cout << "merge-base" << ::std::endl;
  ::std::cout << "patch-base" << ::std::endl;
  return 0;
}
EOF
git add main.cc
git commit -m "patch-base"

cat >main.cc <<EOF
#include <iostream>

int main() {
  ::std::cout << "init" << ::std::endl;
  ::std::cout << "merge-base" << ::std::endl;
  ::std::cout << "patch-base" << ::std::endl;
  ::std::cout << "patch" << ::std::endl;
  return 0;
}
EOF
git add main.cc
git commit -m "patch"

git checkout -b submit dev
git rebase dev^ --onto main || true
