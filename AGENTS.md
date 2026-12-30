# Repository workflow

Do not include `Co-authored-by` trailers in commit messages.

GachaScribe runs on Windows, macOS and Linux. What each system does its own way
is in a module per system (`src/overlay`, `src/hotkeys`): keep `cfg` out of the
rest where a module can hold it. Read
[docs/development.md](docs/development.md) first: this repository holds three Cargo workspaces, the
application, `engine` and `web`, and each selects what the others must not.

Use the installed Tracel `xtask` wrapper. Read `xtask +skill` and `xtask --help`
before changing the task workflow. `cargo xtask` is the fallback alias for
machines without the wrapper. Base commands come from `tracel-xtask`; only `run`,
`bundle`, `package`, `icons` and `web` are ours. Do not duplicate the base checks in scripts.

Use `xtask check format`, `xtask check lint`, `xtask test unit`, `xtask build`
and `xtask validate`. `xtask fix --yes format` intentionally edits this workspace.
They cover the application's workspace; run `cargo fmt`, `cargo clippy` and
`cargo test --release` from `engine` when it changes, and `xtask web lint` when
`web` or `domain` does.
Do not format the sibling Metabolic and Ueye workspaces, and keep their paths:
`cargo fmt --all` would, because it also formats dependencies used by path. Name
the packages instead: `cargo fmt -p gachascribe -p gachascribe-domain -p xtask`.
Do not impose a persistent Cargo jobs cap in this repository. Any explicit
resource limit should be an agreed invocation override, not a silent repository
default. Never interrupt a user's active build.

This computer is used for games. Never open a window, play a sound, take a global
shortcut or use the graphics card over one: look at the interface with
`--preview`, which draws it on the processor, and ask before anything on screen.
Never use live capture or audible tests as routine maintenance. The hardware
loopback test plays sound and requires an explicitly arranged test.

Keep application arguments after `--`. Use `xtask bundle` and the executable it
makes for use that outlives an automation session.

Preserve user captures, notebooks, reference assets, uncertainty notes and
authentication. Never sign in, accept a consent or run a paid inference for the
user, and never read or print the stored sign-ins.

Never push a version tag unless asked: it publishes a release that installed
copies offer to their users. [docs/releases.md](docs/releases.md) says how.
