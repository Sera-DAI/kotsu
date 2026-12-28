---
name: verify
description: Run Kotsu's full check and a smoke test with made-up data, then report what was verified and what was skipped. Use before opening a PR.
---

# verify

1. Run `python tools/check.py` (full). It stamps HEAD for the push gate only when the tree is
   clean and committed. Fix failures, at most 3 rounds, then stop and call the maintainer with
   the log of each round.
2. Smoke test with made-up data or a temporary folder, never the real data folder:
   `cargo run --manifest-path rust/Cargo.toml -- --sample`, or `-- --data <tmp>` to write to disk.
   With `--data`, the window settings still go to the usual folder: on Linux, set `XDG_DATA_HOME`
   to a temporary folder too.
   The window tests already press keys and click; look here at what they cannot see: the drawing
   and the system's file window (`x`).
3. Android (`gradle -p android :core:test`) needs a JDK 17 and Gradle; where they are missing,
   report the step as **skipped**.
4. Report: verified, skipped (with the reason) and limitations (what only runs on the other
   system). Never write "verified" for what was only seen at a glance.
