# Flaky tests (2026-12-24)

Found while checking the performance fixes on `fix-performance-review-2026-12-23`, but not caused by
them: the test came with `35cecb5`, and it also fails there. Status: **open**.

**Problem 1: [Minor] `crates/remote/src/client/tests.rs:91` -
`a_refusal_by_the_server_is_not_hidden_by_what_ssh_printed` sometimes fails**

- **Where:** Unix only (`#[cfg(unix)]`), so Linux CI can fail at random. Windows does not run it.
- **How often** (WSL): 1 of 12 runs of the crate's tests, then 1 of 30 runs of the `client` tests. Alone it
  passed 1,000 times out of 1,000: it needs other tests running at the same time.
- **Failure:**

  ```text
  assertion `left == right` failed
    left: "Welcome to box"
   right: "the server speaks version 1"
  ```

- **Cause** (from reading the code; it matches the failure): the test's fake server is
  `echo … >&2; cat answer`, which never reads its input. On a busy machine it can end before
  `Client::connect` has written its hello. That write then fails with a broken pipe, so the client
  never reads the refusal, and `Client::over_command` reports what was printed on stderr instead.
- **Is the app affected?** Not by this race: the real server reads the hello before it refuses
  (`crates/remote/src/server.rs:376-393`). Only the test's stand-in answers without reading.
- **Fix:** keep the fake server reading until the client hangs up:

  ```rust
  let script = format!(
      "echo 'Welcome to box' >&2; cat '{}'; cat > /dev/null",
      answer.display()
  );
  ```

- **Fix tried** in a scratch copy, not applied here: 0 failures in 1,000 runs alone and in 30 runs of
  the `client` tests. With a failure this rare, 30 runs prove little; the reason to trust it is that
  the script can no longer end before the hello is written.
- **To check it:** run the `client` tests in a loop on Linux or WSL, not the test alone.
