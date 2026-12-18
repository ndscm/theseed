/**
 * Root-level ndscm directory config for the theseed/dev repo.
 *
 * Defines formatters, bootstrap steps, tidy/lock regeneration, and tests
 * that `nd` orchestrates into a Makefile. See {@link DirConfig} for the
 * schema and lifecycle documentation.
 *
 * Patterns that match a full filename (e.g. `"^package.json$"`) leave the
 * dot unescaped for readability — the risk of over-matching is negligible
 * when the pattern is already anchored to a specific name.
 */
import { type DirConfig } from "@//seed/devprod/ndscm/config/DIR"

export default {
  granularity: {
    style: "linux",
    prefix: "repo: ",
  },
  format: {
    ts: {
      watch: [
        "\\.(ts|tsx|js|jsx|mts|cts|mjs|cjs|css|scss|less|json|yaml|yml|md|mdx|html|vue)$",
      ],
      bazel: {
        build: "//seed/devprod/format/prettier",
        // The prettier must load plugins from the physical node_modules during
        // runtime, so we follow the aspect_rules_js approach to run from the
        // directory of the built prettier binary, which contains the
        // node_modules as sibling. Since aspect_rules_js 3.6.0 the launcher
        // resolves BAZEL_BINDIR relative to $PWD (an absolute path is rejected),
        // so we cd there first and set BAZEL_BINDIR to ".".
        run: 'export BUILD_WORKING_DIRECTORY="$(pwd)" && target="$(realpath "{{TARGET}}")" && cd "$(dirname "{{BAZEL_EXECUTABLE}}")" && BAZEL_BINDIR=. {{BAZEL_RUN}} --write "${target}"',
      },
    },
    cc: {
      watch: "\\.(c|cc|cpp|h|hh|hpp)$",
      run: 'seed/prebuilt/llvm/bin/clang-format -i "{{TARGET}}"',
    },
    container: {
      watch: [
        // sort
        "(^|/)(Containerfile)$",
        "(^|/)(Dockerfile)$",
        "\\.(Containerfile)$",
        "\\.(Dockerfile)$",
      ],
      run: 'seed/prebuilt/shfmt/bin/shfmt -w "{{TARGET}}"',
    },
    go: {
      watch: "\\.(go)$",
      run: 'seed/prebuilt/go/bin/gofmt -w "{{TARGET}}"',
    },
    groovy: {
      watch: "(^|/)Jenkinsfile$",
      bazel: {
        build: "//seed/devprod/format/groovy",
        run: '{{BAZEL_RUN}} --write "$(realpath "{{TARGET}}")"',
      },
    },
    java: {
      watch: "\\.(java)$",
      run: 'seed/prebuilt/llvm/bin/clang-format -i "{{TARGET}}"',
    },
    rust: {
      watch: "\\.(rs)$",
      run: 'seed/prebuilt/rust/bin/rustfmt "{{TARGET}}"',
    },
    sh: {
      watch: [
        // sort
        "(^|/)bootstrap$",
        "\\.(sh)$",
      ],
      run: 'seed/prebuilt/shfmt/bin/shfmt -w "{{TARGET}}"',
    },
  },
  bootstrap: {
    pnpm: {
      // pnpm manages dependencies across the entire monorepo at once and
      // doesn't support concurrent installs, so all ndscm dir configs must
      // delegate to this single entry point.
      target: "node_modules",
      watch: "^pnpm-lock.yaml$",
      run: "seed/prebuilt/pnpm/bin/pnpm install",
    },
    uv: {
      target: ".venv",
      watch: "^uv.lock$",
      run: "seed/prebuilt/uv/bin/uv sync",
    },
  },
  tidy: {
    bazel: {
      target: [
        // sort
        "go.MODULE.bazel",
        "MODULE.bazel",
      ],
      watch: "(^|/)BUILD.bazel$",
      run: "seed/prebuilt/bazel/bin/bazel mod tidy",
      bazel: {
        disableGround: true,
      },
    },
    go: {
      target: "go.mod",
      watch: "\\.go$",
      run: "seed/prebuilt/go/bin/go mod tidy -e",
    },
    gazelle_python: {
      target: "gazelle_python.yaml",
      watch: ["^pyproject.toml$", "^uv.lock$"],
      run: "seed/prebuilt/bazel/bin/bazel run //:update_gazelle_python_manifest",
      bazel: {
        disableGround: true,
      },
    },
    gazelle_build: {
      target: "BUILD.bazel",
      watch: [
        // sort
        "(^|/)BUILD.bazel$",
        "\\.go$",
      ],
      run: "seed/prebuilt/bazel/bin/bazel run //:gazelle",
      bazel: {
        disableGround: true,
      },
    },
  },
  lock: {
    bazel: {
      target: "MODULE.bazel.lock",
      watch: [
        // sort
        "(^|/)BUILD.bazel$",
        "\\.(MODULE.bazel)$",
        "^Cargo.lock$",
        "^MODULE.bazel$",
      ],
      run: "seed/prebuilt/bazel/bin/bazel mod deps --lockfile_mode=update",
      granular: true,
      bazel: {
        disableGround: true,
      },
    },
    cargo: {
      target: "Cargo.lock",
      watch: "(^|/)Cargo.toml$",
      run: "seed/prebuilt/bazel/bin/bazel run @rules_rust//tools/upstream_wrapper:cargo -- build",
      granular: true,
      bazel: {
        disableGround: true,
      },
    },
    go: {
      target: "go.sum",
      watch: "^go.mod$",
      run: "seed/prebuilt/go/bin/go mod tidy -e",
      granular: true,
    },
    pnpm: {
      target: "pnpm-lock.yaml",
      watch: [
        //
        "(^|/)package.json$",
        "^pnpm-workspace.yaml$",
      ],
      run: "seed/prebuilt/pnpm/bin/pnpm install",
      granular: true,
    },
    uv: {
      target: "uv.lock",
      watch: "^pyproject.toml$",
      run: "seed/prebuilt/uv/bin/uv sync",
      granular: true,
    },
  },
  test: {
    bazel_build: {
      watch: "^.*$",
      run: "seed/prebuilt/bazel/bin/bazel build //...",
      bazel: {
        disableGround: true,
      },
    },
    bazel_test: {
      watch: "^.*$",
      run: "seed/prebuilt/bazel/bin/bazel test //...",
      bazel: {
        disableGround: true,
      },
    },
  },
  merge: {
    bazel: {
      watch: "(^|/)MODULE.bazel.lock$",
      run: 'seed/vendor/bazel/merge/merge-module-bazel-lock.sh "$(realpath "{{TARGET}}")"',
    },
    cargo: {
      watch: "(^|/)Cargo.lock$",
      run: 'seed/prebuilt/rust/bin/cargo run --locked --manifest-path seed/devprod/rust/merge-cargo-lock/Cargo.toml -- "$(realpath "{{TARGET}}")"',
    },
    go: {
      watch: [
        // sort
        "(^|/)go.mod$",
        "(^|/)go.sum$",
      ],
      run: 'seed/prebuilt/go/bin/go run -modfile=seed/devprod/go/merge/merge.mod ./seed/devprod/go/merge "$(realpath "{{TARGET}}")"',
    },
    pnpm: {
      watch: "(^|/)pnpm-lock.yaml$",
      run: 'seed/prebuilt/rust/bin/cargo run --locked --manifest-path seed/devprod/ts/merge-pnpm-lock/Cargo.toml -- "$(realpath "{{TARGET}}")"',
    },
    uv: {
      watch: "(^|/)uv.lock$",
      run: 'seed/prebuilt/rust/bin/cargo run --locked --manifest-path seed/devprod/python/merge-uv-lock/Cargo.toml -- "$(realpath "{{TARGET}}")"',
    },
  },
} satisfies DirConfig
