---
name: systematic-debug
description: "Systematic debugging: locate a defect's root cause in four steps (reproduce → isolate → hypothesize and verify → confirm root cause), with a catalogue of common root-cause patterns. Trigger when a bug, anomaly, or failing test needs a root cause rather than trial and error."
---

# Systematic Debug

> **Purpose**: root-cause methodology — reproduce / bisect / logs / hypothesis testing, instead of "change something and see".

## Debugging flow

### 1. Reproduce
- **Stable reproduction is the precondition**: a bug you cannot reproduce reliably cannot validate a fix.
- Record the reproduction steps (environment / input / timing).
- If intermittent: record the frequency and triggering conditions (e.g. "~75% failures under coverage instrumentation").

### 2. Isolate
- **Bisect**: narrow the range step by step — comment out half the code and see whether the bug survives.
- **Minimal reproduction**: strip down to the smallest failing case (remove unrelated code / data).
- **Environment comparison**: does the same code behave differently across environments (OS / build mode / dependency versions)?

### 3. Hypothesize and verify
- **Hypothesize first, then verify**: list candidate causes and test them one by one.
- **Change one variable at a time**: simultaneous changes make the effective fix unattributable.
- **Verification tools**: logs / assertions / debugger / unit tests.

### 4. Confirm the root cause
- After fixing, **explain why the fix works** (if you cannot, you have not found the root cause).
- Reverse-check: revert the fix and see whether the bug returns.
- Look for siblings: does the same root cause exist on other code paths?

## Debugging discipline

- **Never skip verification on a hunch**: "I think it is here" ≠ "this is the root cause".
- **Record dead ends honestly**: document detours (lessons learned); do not hide them.
- **Never silently downgrade a flaky test**: flag timing-related flakiness (R3 forbids silent downgrades).
- **Never close out an unconfirmed root cause**: an unconfirmed root cause means the fix is not done.

## Common root-cause patterns

| Pattern | Symptom | Where to look |
| --- | --- | --- |
| Timing race | intermittent failures | locks / atomic ordering / channel timing |
| Stale cache | "my change had no effect" | clear the cache / verify the invalidation path |
| Environment difference | "works on my machine" | compare OS / build mode / dependency versions |
| Resource leak | crashes after long runs | handle / connection / memory counts |
| Encoding problem | mojibake / parse failures | UTF-8 / BOM / escape characters |
