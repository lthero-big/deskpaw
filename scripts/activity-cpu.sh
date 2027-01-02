#!/usr/bin/env bash
# Run from repository root with a local baseline revision. Build time excluded.
set -euo pipefail
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
git archive "${1:-origin/main}" | tar -x -C "$work"
mkdir -p "$work/crates/core/examples"
# The baseline draws in all three modes.
sed '/let mut activity =/d; /let typing =/d; /pet.step_aside/d; /let mut gate =/d; /if i % 9/,/^        }/d; /if gate.hidden()/,/^        }/d' crates/core/examples/activity_cpu.rs > "$work/crates/core/examples/activity_cpu.rs"
for root in "$work" .; do
  if [[ "$root" == . ]]; then echo "After"; else echo "Before"; fi
  cargo build --locked --release --manifest-path "$root/Cargo.toml" -p cat-core --example activity_cpu --target-dir target/activity
  python3 - <<'PY'
import resource, subprocess
def cpu():
    r = resource.getrusage(resource.RUSAGE_CHILDREN)
    return r.ru_utime + r.ru_stime
for mode in ('idle','follow','fullscreen'):
    start = cpu()
    subprocess.run(['target/activity/release/examples/activity_cpu', mode], check=True)
    # 600,000 frames at 60 Hz represent 10,000 seconds.
    print(mode, '%.5f%% of one core at 60 Hz' % ((cpu()-start)/100))
PY
done
