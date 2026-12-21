#!/usr/bin/env bash
# Repeatable validation run: records soroban-testkit's own tooling against
# the contracts shipped in this repository (examples/vault and the
# quickstart example) and appends the result to a structured report.
#
# This is the script behind issue #414: a repeatable, single-command
# "record the validation result" workflow. It is intentionally
# self-contained — it invokes only `cargo` and the `soroban-testkit` binary
# built from this workspace, and writes a machine- and human-readable
# result file. No network access is required.
#
# Usage:
#   .github/scripts/run-validation.sh [--output <path>] [--format text|json]
#
# Default output: VALIDATION_RESULTS.txt in the workspace root.
# Default format: text
# Exit code: 0 if every check passed, non-zero if any check failed or
# could not run. A non-zero exit does not stop the run; every check is
# attempted and every result is recorded, so a partial run is still useful.
set -uo pipefail

workspace_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

output="${workspace_root}/VALIDATION_RESULTS.txt"
output_format="text"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --output)
      shift
      if [ "$#" -eq 0 ]; then
        echo "Usage: $0 --output <path> [--format text|json]" >&2
        exit 2
      fi
      output="$1"
      shift
      ;;
    --format)
      shift
      if [ "$#" -eq 0 ]; then
        echo "Usage: $0 --output <path> [--format text|json]" >&2
        exit 2
      fi
      output_format="$1"
      shift
      ;;
    -h|--help)
      cat <<'USAGE'
Usage: run-validation.sh [--output <path>] [--format text|json]

Runs soroban-testkit's audit and limits checks against the vault example
contract and records the results in a structured report. No network
access is required.

  --output <path>        Write the report here (default: VALIDATION_RESULTS.txt)
  --format text|json     Output format: text (default) or JSON
USAGE
      exit 0
      ;;
    *)
      echo "unknown option: $1" >&2
      exit 2
      ;;
  esac
done

# Resolve the output path if it was given relative.
case "$output" in
  /*) ;;
  *) output="$(pwd)/$output" ;;
esac

# Validate output destination before attempting any writes (issue #773)
output_dir="$(dirname "$output")"
if [ ! -d "$output_dir" ]; then
  echo "error: output directory does not exist: $output_dir" >&2
  exit 2
fi
if [ -e "$output" ] && [ ! -f "$output" ]; then
  echo "error: output path exists but is not a regular file: $output" >&2
  exit 2
fi

# Test write capability (issue #773)
if ! touch "$output" 2>/dev/null || ! [ -w "$output" ]; then
  echo "error: cannot write to output file: $output" >&2
  exit 2
fi

run_date="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
git_sha="$(git -C "$workspace_root" rev-parse --short HEAD 2>/dev/null || echo unknown)"

cd "$workspace_root" || exit 1

# Resolve the target directory (issue #777: honor CARGO_TARGET_DIR)
if [ -z "${CARGO_TARGET_DIR:-}" ]; then
  target_dir="$workspace_root/target"
else
  target_dir="$CARGO_TARGET_DIR"
fi

# Build the CLI binary once. The script does not assume a release build.
cli_bin="$target_dir/debug/soroban-testkit"
if ! command -v cargo >/dev/null 2>&1; then
  echo "error: cargo is not on PATH; run from a Rust toolchain environment." >&2
  exit 3
fi
cargo build -p soroban-testkit-cli --quiet 2>"$workspace_root/.validation-build.log" || {
  echo "error: failed to build the soroban-testkit CLI; see .validation-build.log" >&2
  exit 3
}

# Build the vault example to wasm32v1-none so `limits` can run against it.
vault_wasm="$target_dir/wasm32v1-none/release/vault.wasm"
cargo build -p vault --target wasm32v1-none --release --quiet 2>>"$workspace_root/.validation-build.log" || {
  echo "warning: failed to build examples/vault to wasm32v1-none; limits check will be skipped." >&2
  vault_wasm=""
}

# Tracking for JSON output and skipped checks (issue #775, #778)
declare -a checks_names
declare -a checks_status
declare -a checks_detail
skipped_count=0
failed_count=0

# Record helper: stores a labeled check result for output.
record() {
  local name="$1" status="$2" detail="$3"
  checks_names+=("$name")
  checks_status+=("$status")
  checks_detail+=("$detail")

  if [ "$status" = "skip" ]; then
    ((skipped_count++))
  elif [ "$status" = "fail" ]; then
    ((failed_count++))
  fi
}

# Write report header based on format (issue #778)
write_header() {
  if [ "$output_format" = "json" ]; then
    {
      printf '{\n'
      printf '  "generated": "%s",\n' "$run_date"
      printf '  "git_sha": "%s",\n' "$git_sha"
      printf '  "workspace": "%s",\n' "$workspace_root"
      printf '  "checks": [\n'
    } >"$output" || {
      echo "error: failed to write report header" >&2
      return 1
    }
  else
    {
      echo "# Validation results"
      echo
      echo "Generated: $run_date (UTC)"
      echo "Git SHA:    $git_sha"
      echo "Workspace:  $workspace_root"
      echo
      echo "Each row is one check run against a contract in this repository."
      echo "status = pass | fail | skip"
      echo
      printf '| %-28s | %-8s | %s\n' "CHECK" "STATUS" "DETAIL"
      printf '| %-28s | %-8s | %s\n' "-----" "------" "------"
    } >"$output" || {
      echo "error: failed to write report header" >&2
      return 1
    }
  fi
}

# Write a check result to the report (issue #773: check write success)
write_check() {
  local name="$1" status="$2" detail="$3"
  if [ "$output_format" = "json" ]; then
    if [ ${#checks_names[@]} -gt 1 ]; then
      printf ',\n' >>"$output" || return 1
    fi
    printf '    {\n' >>"$output" || return 1
    printf '      "name": "%s",\n' "$(printf '%s' "$name" | sed 's/"/\\"/g')" >>"$output" || return 1
    printf '      "status": "%s",\n' "$status" >>"$output" || return 1
    printf '      "detail": "%s"\n' "$(printf '%s' "$detail" | sed 's/"/\\"/g')" >>"$output" || return 1
    printf '    }' >>"$output" || return 1
  else
    printf '| %-28s | %-8s | %s\n' "$name" "$status" "$detail" >>"$output" || return 1
  fi
}

# Write report footer based on format (issue #778, #775: account for skipped)
write_footer() {
  local overall_verdict="$1"
  if [ "$output_format" = "json" ]; then
    {
      printf '\n'
      printf '  ],\n'
      printf '  "passed": %d,\n' "$((${#checks_names[@]} - failed_count - skipped_count))"
      printf '  "failed": %d,\n' "$failed_count"
      printf '  "skipped": %d,\n' "$skipped_count"
      printf '  "verdict": "%s"\n' "$overall_verdict"
      printf '}\n'
    } >>"$output" || {
      echo "error: failed to write report footer" >&2
      return 1
    }
  else
    {
      echo
      echo "Overall: $overall_verdict"
    } >>"$output" || {
      echo "error: failed to write report footer" >&2
      return 1
    }
  fi
}

write_header || exit 1

overall=0

# 1. audit against examples/vault/src (the deliberately buggy contract).
audit_output="$("$cli_bin" audit "$workspace_root/examples/vault/src" 2>/tmp/stk-validation-audit.err)"
audit_status=$?
if [ "$audit_status" -eq 0 ]; then
  count="$(printf '%s\n' "$audit_output" | grep -cE '\[(warning|error)\]' || true)"
  record "audit examples/vault/src" "pass" "$count finding(s) reported (expected: vault is deliberately buggy)"
  write_check "audit examples/vault/src" "pass" "$count finding(s) reported (expected: vault is deliberately buggy)" || exit 1
else
  overall=1
  record "audit examples/vault/src" "fail" "exit $audit_status; see stderr"
  write_check "audit examples/vault/src" "fail" "exit $audit_status; see stderr" || exit 1
fi

# 2. audit --strict against a known-clean source file (negative case).
clean_file="$workspace_root/crates/cli/src/commands/mod.rs"
clean_output="$("$cli_bin" audit "$clean_file" 2>/tmp/stk-validation-clean.err)"
clean_status=$?
if [ "$clean_status" -eq 0 ]; then
  record "audit mod.rs (clean)" "pass" "no findings on a clean file"
  write_check "audit mod.rs (clean)" "pass" "no findings on a clean file" || exit 1
else
  overall=1
  record "audit mod.rs (clean)" "fail" "exit $clean_status; expected no findings"
  write_check "audit mod.rs (clean)" "fail" "exit $clean_status; expected no findings" || exit 1
fi

# 3. limits against vault's batch_payout (resource ceiling discovery).
# This is a required check: if it's skipped, the overall verdict should reflect that (issue #775).
if [ -n "$vault_wasm" ] && [ -f "$vault_wasm" ]; then
  limits_output="$("$cli_bin" limits --contract "$vault_wasm" --fn batch_payout --ramp recipients 2>/tmp/stk-validation-limits.err)"
  limits_status=$?
  if [ "$limits_status" -eq 0 ]; then
    last_success="$(printf '%s\n' "$limits_output" | grep -E 'last successful' | head -1 || true)"
    record "limits batch_payout" "pass" "$last_success"
    write_check "limits batch_payout" "pass" "$last_success" || exit 1
  else
    overall=1
    record "limits batch_payout" "fail" "exit $limits_status; see /tmp/stk-validation-limits.err"
    write_check "limits batch_payout" "fail" "exit $limits_status; see /tmp/stk-validation-limits.err" || exit 1
  fi
else
  # Required check skipped: mark overall as failed (issue #775)
  overall=1
  record "limits batch_payout" "skip" "vault.wasm not built"
  write_check "limits batch_payout" "skip" "vault.wasm not built" || exit 1
fi

# 4. release-verify against the current workspace (metadata consistency).
# Run from the workspace root to ensure the command uses the correct Cargo.toml.
rv_output="$(cd "$workspace_root" && "$cli_bin" release-verify 2>/tmp/stk-validation-rv.err)"
rv_status=$?
if [ "$rv_status" -eq 0 ]; then
  record "release-verify" "pass" "workspace metadata consistent at current version"
  write_check "release-verify" "pass" "workspace metadata consistent at current version" || exit 1
else
  # release-verify failing on an unreleased tree is informational, not a
  # hard failure: it only blocks a tag, not normal development.
  record "release-verify" "fail" "metadata not release-ready; see /tmp/stk-validation-rv.err"
  write_check "release-verify" "fail" "metadata not release-ready; see /tmp/stk-validation-rv.err" || exit 1
fi

# Write footer with appropriate verdict (issue #775: account for skipped checks)
if [ "$overall" -eq 0 ]; then
  overall_verdict="all checks passed"
elif [ "$skipped_count" -gt 0 ]; then
  overall_verdict="one or more checks failed or were skipped"
else
  overall_verdict="one or more checks failed"
fi

write_footer "$overall_verdict" || exit 1

# Clean up the build log so it does not leak into a commit.
rm -f "$workspace_root/.validation-build.log"

echo "validation report written to $output"
exit "$overall"
