# Caprice Web

Caprice in the browser: an independent copy of the desktop word processor (`~/Projects/caprice`,
copied at `5c87d3d`), to be built for WebAssembly. The desktop Caprice is never changed from here.
The plan, step by step, is `WEB_PLAN.md`. The native build stays: it runs the tests, and keeps its
data in its own folder (`caprice-web`), apart from the desktop app's.

A word processor in Rust on egui/eframe 0.36. **Read `ARCHITECTURE.md` before changing
behaviour**: its rules (§4) say what depends on what, and which tests guard each rule.

## Commands

- `cargo build`, `cargo test` (headless, about 13 s), `cargo clippy --all-targets`
- Browser: `web/build.sh` (nightly, std built with atomics; into `web/dist`), then
  `node web/serve.mjs 8080` (it sends the two headers workers need) and open http://localhost:8080/.
  `node web/smoke.mjs <dir>` with the server running: headless Chromium, screenshots, page errors.
  `cd web && npm install` once for it. Trunk and `wasm-bindgen-cli` 0.2.130 come from `cargo install`.
- Deploy, by hand only: `gh workflow run deploy.yml` (or Actions › Deploy): it deploys the build
  `ci.yml` tested for the newest commit on `main`, checks the live site with the smoke test, and
  rolls back if that fails. From this machine, as a last resort: `web/build.sh`, then
  `cd web && npx wrangler deploy` (Cloudflare Workers,
  static files from `web/dist`, headers from `web/_headers`; see `DEPLOY_PLAN.md`). Live at
  https://caprice-web.caprice-web-checks.workers.dev; check it with
  `CAPRICE_URL=<that address> node web/smoke.mjs <dir>`. Never deploy without being asked.
- Stories API (`web/api`, R33): `cd web && node --test api/api.test.mjs` (Miniflare: the Workers runtime, R2 and
  the Durable Object in memory; about 16 s). Its limits are `vars` in `web/wrangler.jsonc`, among them the
  scenes a day (10 for now) Claude paints for the browser (`/api/scene`, with the secret `ANTHROPIC_API_KEY`; tests
  answer with a stand-in Claude), and the rounds a day of theme programs Claude writes (`/api/theme-program`,
  `api/theme.js`, its prompt `theme-sdk/GUIDE.md` with the SDK and the ported themes).
- Theme programs (R36): `themes/build.sh` builds `themes/*/theme.rs` against `theme-sdk/` into
  `tests/fixtures/` (rustc 1.99.1, `-t wasm32-unknown-unknown`; the tests play the sources, so run
  it after changing a theme or the SDK); `node --test web/theme-worker.test.mjs`
  checks the browser's host against the tests' (`CAPRICE_FIXTURES=1 cargo test` keeps its words).
  The compiler the tab builds themes with is packed by `web/build.sh` (`toolchain/pack.mjs`, into
  `web/dist/toolchain`) from the investigation's GitHub release that `toolchain/release.json` pins:
  `node toolchain/fetch.mjs` once (or the checkout in `~/Projects/rust-compiler-wasm-investigation`).
  It needs rustup's 1.99.1 and `brotli`; `CAPRICE_TOOLCHAIN=0 web/build.sh` leaves it out.
- `cargo mutants` for untested code. `/tmp` is a small tmpfs here: set `TMPDIR` to a dir on disk.
- Word output check: `CAPRICE_SAMPLE_OUT=out.docx cargo test sample_docx`, then
  `soffice --headless --convert-to pdf out.docx`
- Print output check: `CAPRICE_SAMPLE_PDF=out.pdf cargo test sample_pdf`, then `pdftoppm -png out.pdf page`

## Done means

- **`./check.sh` passes before anything is pushed.** It is every check CI makes (CI calls the same
  script), so a failure there should have shown here first; the points below say what is in it.
  While working, run the ones your change touches (`./check.sh clippy api`); all of them
  take about 15 minutes.
- **A pull request is done when CI is green on its last commit**, not when it is opened. Look at the
  run after each push. If it failed, read the log (`gh run view <id> --log-failed`), fix the cause and
  push again, without being asked; never hand back a red one without saying so and why.
- A failure your change did not cause is fixed where it comes from, in a commit of its own, so the
  next change does not meet it: never by running it again until it passes, or by loosening a check.
- `cargo test` passes, and clippy has no warnings beyond the ones already there (15 today).
- `web/build.sh` builds, and `web/smoke.mjs` passes (it exits 1 on any failed check or page error).
- `node --test web/api/api.test.mjs` passes when `web/api` or `web/wrangler.jsonc` changed, and
  `node --test web/theme-worker.test.mjs` when theme programs' hosts or fixtures did.
- CI (`.github/workflows/ci.yml`) runs all of these on every push, plus `cargo deny check`
  (`deny.toml`: vulnerabilities, licences, sources). Advisories are published on any day, so a change
  fails only for those it brings in; for the ones already on `main`, `advisories.yml` looks every day
  and opens an issue. A new advisory is looked at, not ignored
  blindly: fix it, or name it in `deny.toml` with the reason it does not reach Caprice.
- **Nothing CI uses changes by itself**: Rust (`RUST` in `check.sh`), the nightly, tools, actions and
  npm packages are fixed versions, moved on by a commit. A new check goes in `check.sh`, never in
  `ci.yml` alone, and must not fail for something outside the repository.
- The browser build uses the nightly named in `web/build.sh`; change the date there only, with
  `rustup toolchain install <it> -c rust-src -t wasm32-unknown-unknown`.
- Behaviour you can see in the app has an app-level test (`Harness` in `main.rs`). A bug fix has a
  test that fails without the fix: check that it does.
- If a change alters a rule in `ARCHITECTURE.md`, or adds one, update the file in the same commit.

## Keeping the rules growing

`ARCHITECTURE.md` §4 should cover every part of the code, and it grows as the code does. Without
being asked, whenever you:

- find a bug whose cause was an unwritten dependency between parts of the code,
- add a feature that other code must now keep in step with (a cache, a derived value, a new kind
  of page or character, a new file field, a new Word mapping),
- or notice that a rule there is wrong, too narrow, or names code or tests that no longer exist,

then add or adjust the rule in the same change: what holds, why, what to check when touching it,
and the tests that guard it (write the test if there is none). Add a line to §5 if it is a common
kind of change, and to §7 if it records a design decision. Keep the "Rules that bite most often"
list below in step when a rule is important enough. Say in your summary which rules you added or
changed.

## Code style

- **Do not run `cargo fmt`.** The code is not in rustfmt's default style; it would rewrite
  hundreds of places. Match the surrounding code by hand: lines up to about 130 characters,
  short ones preferred.
- Comments are plain English prose that say why, in the voice of the existing ones ("The caret
  goes before or after the block, like a picture."). Module comments (`//!`) explain the idea.
- Test names are sentences of the behaviour (`the_caret_stays_in_the_story_around_long_contents`).
  Test what the user sees (page shown, caret, text) rather than internals.
- Commit messages: `Area: what changed`, then a blank line and bullets or a short paragraph.

## Rules that bite most often

Full list with reasons and tests in `ARCHITECTURE.md` §4.

1. **Text changes go through `Doc::apply`** (via `apply_edit` / `replace_range`). Page settings
   and picture size/rotation are the deliberate exceptions: `full_paginate`, not undoable.
2. **Paragraph formatting is on the terminator**, so an edit can reformat its paragraph from the
   start. Reflow starts at the page where the edited paragraph begins.
3. **Incremental pagination must equal full pagination.** Add a test that compares them for
   anything new whose size depends on text elsewhere.
4. **Pages are measured at page size.** Anything drawn zoomed takes its height from the page-size
   layout × zoom.
5. **A page index is not a caret position.** Show a page with `turn_to` / `go_to_page`, never with
   `set_caret(spans[i].start)`. Contents pages hold no text.
6. **Derived things must not depend on their own results** (the contents' page count comes from
   the titles only).
7. **Notes, scenes, text boxes and page numbering changes are char positions outside the text.**
   Anything that rewrites text without `Doc::apply` must move them. Page numbers come from
   `Doc::page_numbers`, never `i + 1`.
8. **Files hold only stored state.** New fields get `#[serde(default)]`; old formats are converted
   in `DocFile::into_doc`.
   The garden's most pages (`Doc::garden`) are not: they never shrink while a story is open, and
   a story opened is counted from its pages (R30).
9. **Every formatting feature needs a Word mapping** in `export.rs`, or a decision that it has none.
   Text pasted from elsewhere (`paste.rs`, R37) reads it from HTML and Markdown where they have it,
   and puts a paragraph's format only on paragraphs all pasted.
10. **Tests never call Claude** unless marked `#[ignore]` and calling `claude::allow_live()`.
11. **Print draws `App::underlay`, `PageLayout::ink` and `App::furniture`**, in that order (boxes behind
    the text; the text and pictures; header, footer, boxes in front). Anything new
    drawn on a page goes into one of them, or it is not printed. None of them moves a page break.
    Tests never reach the system's printers: they set `App::print.spooler`.
    The magic themes' garden, houses, ships, forest, reef, the lake and its igloos, vines and starlings, balloon, dragon and octopus (`eggs.rs`),
    and a theme of one's own's picture, pieces and carrier (`eggs/own.rs`), and a theme program's shapes (`eggs/program.rs`),
    are deliberately in none of them, and move no text.
12. **A story with a file saves itself; every story keeps versions by its id.** Anything that
    starts another story sets `story_id` and calls `Keeper::opened`. Leaving still offers to drop
    the changes since saving by hand (`as_saved`). `Harness` turns autosave, versions, the
    word goal's file, the list of stories last opened, the theme's file and the page bar's off: tests write
    nothing outside their own folders. A story is one story in every browser: words a clash
    replaces are kept a week as a backup (`keep_backup`), never as a story beside it (R33).
13. **Colours around the page come from `theme::pal()`**, never literals; the page itself (`PAPER`, `INK`)
    is the same in every theme.
    Pictures (the emblem, the garden, houses, ships and sea, the forest and its lanterns, the reef, its fish and the octopus, the snowy hillside, its lake and igloos, the vineyard and its starlings, balloon and dragon, a theme of one's own's drawing) and Google's sign-in button keep their own colours.
    A theme of one's own (`Theme::Own`) has its palette from `Themes::palette`, never `Theme::palette`.

14. **The desktop and the browser differ only in `platform.rs`.** Background work is
    `platform::spawn` with a `platform::Waker`, never a `Context` or a lock shared with the frame;
    files are `platform::fs` (IndexedDB in the browser); file dialogs are a `platform::Dialog` to
    `ask_path` (in the browser: the shelf, the page's picker, or a download); the time is
    `platform::since_epoch`; a theme program is run by `platform::program` and built by
    `platform::compiler`; requests to Caprice's own server are `platform::send`, through
    `cloud::Server` (a stand-in in tests); the clipboard beyond egui's plain text is
    `platform::pasted_html` and `platform::read_clipboard` (a stand-in in tests).
    What must happen while the page is hidden goes in `App::logic`.
    `clippy.toml` flags the `std` calls that panic or fail in the browser. The browser's
    Content-Security-Policy forbids evaluating code: no library may (`web/csp.mjs`).

15. **A theme of one's own is one SVG that Caprice plays** (`own.rs`, R35): made readable once on
    import (layer names to ids, links out of the file taken away), refused with reasons if its desk
    does not move, read and rendered off the frame. Its parts are cut out by turning the groups
    around them into `<defs>` (what they define stays), never with `display`. A new setting or kind
    of motion goes into the guide and the template too.

16. **A theme that is a program (R36) draws only shapes, in a sandbox, a frame behind.** It is
    checked on every load (`eggs::program::check`: only `host` imported, the world's exports, at
    most 32 MB declared, WebAssembly 2.0 without SIMD), runs in a worker of its own, and at most
    450 000 points a frame are drawn. No WebAssembly runs in the tests: each module stands for its
    theme's source played natively (`themes/played`, `platform::program::played`), or for what the
    test says (`stand_in`). `caprice:theme@1.0.0` is never edited once published: a change is a new
    version, taught to the browser's host (`web/theme-worker.js`), the tests' player and the reader,
    with `themes/echo` and the fixtures made again (CI fails if a fixture is not its source built).
    It zooms about the ground the theme names; what it puts in the window is never zoomed. It is
    built in the writer's tab by one toolchain whose id names all a build depends on
    (`toolchain/pack.mjs`, `web/compiler/`), every path as the tab has it (`/theme/theme.rs`), so a
    source is the same bytes everywhere: flags change in `themes/build.sh` and `pack.mjs` together.
    The compiler is ended once it has answered (it holds a gigabyte). A writer never imports or
    exports a program: it is made with Claude (`making.rs`: the compiler's words go back to Claude,
    never to the writer, and a version that worked is never lost) or taken from the gallery, which
    publishes only what its owner built again in Caprice byte for byte and saw play, signed by the
    Worker (`GALLERY_SIGNING_KEY`; the app checks `own::GALLERY_KEY` each time it reads the shelf). The Magic
    Snow and the Magic Vineyard have twins, `themes/snow` and `themes/vineyard`: a change to
    `eggs/snow.rs`, `eggs/vineyard.rs` or `eggs/country.rs` is made there too (a test compares them
    frame by frame).

## Files

- Tracked: `README.md`, `ARCHITECTURE.md`, `AGENTS.md`; `theme-sdk/`, `themes/`, `tests/fixtures/`, `toolchain/`
  and `web/compiler/` (R36).
- Local, untracked planning notes: `TECHNICAL_DESCRIPTION.md` (older, superseded by
  `ARCHITECTURE.md`), `FORK_REQUIREMENTS.md` (when to fork egui), `CHAPTERS_PLAN.md`, `WEB_PLAN.md`,
  `THEME_PROGRAMS_PLAN.md` (themes Claude writes as sandboxed WebAssembly programs, for the gallery).
