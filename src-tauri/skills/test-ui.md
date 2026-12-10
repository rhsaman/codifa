---
name: Test UI
description: Live-test ANY project's UI in a browser — reuse the project's own dev server or existing UI harness, drive the real page, assert on the DOM and take screenshots with the browser tools.
keywords: live test UI, UI test, renderer harness, UI/UX, frontend check, layout, CSS, panel, composer, تست لایو, تست UI, تست فرانت, تست رابط کاربری, چیدمان, استایل
---

# Test UI (live UI verification)

Verify a frontend change in a browser against the page the user actually sees,
and report evidence per behavior. This skill is the PROCEDURE; the project
supplies the dev server and, when it has one, its own harness. It works for any
project in the workspace — never assume a specific framework, port, folder or
component tree.

## 1. Find the project's own entry point (never invent one)

- Find the dev command and port from the project itself: its scripts
  (`package.json`, `Makefile`, `Cargo.toml`, `docker compose`, README) or the
  request that is already running. Check FIRST whether it is already up
  (`lsof -nP -iTCP -sTCP:LISTEN`, `ps aux | grep`, the project's status
  command).
- Look for an EXISTING UI harness / component-test entry: a `tests/ui/` or
  `harness.html`, Storybook, Vitest/Playwright browser mode, a preview route.
  If one exists, that is the harness — drive it.
- Only when nothing is running, start the project's normal dev command ONCE.
  Never kill or restart a server you did not start, and never stand up your
  own ad-hoc server, HTML shell or driver script next to it.
- Stop only what YOU started.

## 2. Reach the screen under test

- Navigate to the exact route/URL that renders the changed component; read the
  printed dev URL and the router instead of guessing a port or path.
- If the project's harness stubs its backend, stay inside the flows it stubs;
  for real data, use the dev server with its normal API.
- Seed session/auth or store state through the project's own hooks; never
  monkey-patch the bundle to force a screen.

## 3. Drive and observe

- Interact the way a user does: type into the real input, click real buttons,
  dispatch paste/drag events.
- Assert on the DOM for behavior (element presence, class, text) and take a
  screenshot whenever layout or visuals are part of the claim.
- Keep one piece of evidence per claim: selector + observed vs expected, or a
  screenshot path.

## 4. Report

- One verdict per behavior you were asked to verify, with its evidence.
- State what the harness does NOT cover (real streaming, auth, external APIs)
  instead of implying it was verified.

## Gotchas

- Modern UI frameworks re-render asynchronously: wait ~300–500ms or re-evaluate
  after a state change before asserting.
- A synthetic (untrusted) paste event never inserts native text: assert on the
  app's handler result (e.g. a preview node), not on the input value.
- Re-read the dev server's printed URL on every run — the default port is often
  taken.
- Verify against the app's normal dev mode, never a release/production build.
