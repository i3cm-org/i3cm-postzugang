# Postzugang developer reference

This reference describes the interfaces of Postzugang as they are built: the module `postzugang`
in version 0.14.1, the way module `mail-imap-proposal` in version 0.1.0 and the drone `i3cm-postzugang` in version 0.8.1. It is for developers of modules
and drones that work with Postzugang, and for reviewers.

How the parts fit together is explained in [architecture.md](../architecture.md). Setup, rights
and risks are in the [tenant administrator guide](../tenant-admin/README.md). Containers, networks
and error codes are in the [operator guide](../operator/README.md). This reference does not repeat
them.

## The two parts

| Part | Where | What it is |
|---|---|---|
| Module `postzugang` | `i3cm/`, `ops/` | A module of the kernel. The declarative part (`i3cm/`) holds types, profiles, an aspect, filters, hooks, a schedule, display texts and UI templates. The code (`ops/`) is a WebAssembly component with the operations, the hook and the schedule. |
| Drone `i3cm-postzugang` | `src/` | A separate program, one per tenant. It talks to the kernel over the REST API with the token of a drone account. It controls two DavMail tools (`signin`, `work`) through the i3cm-runner and talks IMAP to DavMail. It keeps the tokens in an encrypted store. |

The module never holds a token. It holds the state: connections, sign-ins, the settings. The drone
holds the tokens and reports every change of state through operations of the module.

## How they talk

- **Drone account.** A tenant administrator creates a drone account and names it in the settings
  with `setDrone`. Only reports of this account count; every other caller of a drone operation
  gets `pz.not_the_drone`.
- **Reading.** The drone reads connections and sign-ins with the profile `signer` through the REST
  API (`GET /v1/objects/{id}`, `GET /v1/types/{type}/objects`).
- **Reporting.** The drone writes nothing directly. It calls the operations `signInStart`,
  `signInCode`, `signInDone`, `signInFailed`, `connectionState`, `forgotten`, `makeMailbox`, `mailboxCreated` and
  `importState` (`POST /v1/modules/postzugang/ops/{op}`). A hook refuses every direct write to the
  objects of the module, for every identity except the module's carrier.
- **People.** People call `connect`, `signIn`, `cancelSignIn`, `pauseFetching`,
  `resumeFetching`, `disconnect`, `remove`,
  `forceRemove` and `setDrone`, through the UI or the API.

## Dependencies

| Module | Why |
|---|---|
| `base` | Rooms, accounts (`base:PersonAccount`, `base:DroneAccount`), the kernel. |
| `mail` | Holds one mailbox (`mail:Mailbox`) per connection with the fetched mails, and the deposit orders. The module calls its operation `createConnectionMailbox` (`makeMailbox`), the drone its operations `import`, `depositJob`, `deposited` and `draftsFolderFound`, and reads the mailboxes. |
| `tasks` | Its type `tasks:Task` marks a connection whose sign-in expired. See [the task](types.md#task-sign-in-again). |
| `mail-imap-proposal` (not required) | The way module of the drone that deposits: the profile `depositor` and the lists `readyToDeposit` and `mailboxesWithoutDraftsFolder`. See [its README](../../ways/mail-imap-proposal/README.md). |

`module.ts` declares `requires: ["base", "dms", "mail", "tasks"]` and `minKernel: "0.13.0-beta.5"`. `mail` does not depend on `postzugang`: it reads
a connection as a plain object by its id, and the connection stores the id of the mailbox as a
plain string.

## Pages

| Page | Content |
|---|---|
| [types.md](types.md) | Types, attributes, enums with stored values and display texts, the aspect, filters, profiles and rights, rooms, settings. |
| [operations.md](operations.md) | Every operation with caller, parameters, answer, state changes and errors; the hook; lifecycle and schedule; the state machines of connection and sign-in. |
| [drone-protocol.md](drone-protocol.md) | The interfaces of the drone: to the module (cycle, sign-in by device code, reconciliation), to `mail` (mailbox, import, deposit), to the tools (runner HTTP, IMAP). The security model in brief. |

## Layout

```
product/
  Cargo.toml            the drone (crate i3cm-postzugang)
  src/                  the drone
  i3cm/
    module.ts           name, requirements, rooms, profiles, carrier, filters, operations, hooks, schedule
    index.ts            re-exports the types for other modules (@i3cm/postzugang)
    types/postzugang.ts
    aspects/postzugang.ts
    i18n/en.ftl, de.ftl
    ui/postzugang.html, postzugang.ts
  ops/
    wit/module.wit      the kernel's WIT world i3cm:module@0.13.0, unchanged from i3cm-base v0.13.0-beta.7;
                        SHA256SUMS holds the checksum that release publishes, and the CI compares it
    logic/              crate postzugang-logic: the operations against a small Host trait, with tests
    component/          crate postzugang-ops: the WebAssembly component, Host on the kernel's connection
  ways/
    mail-imap-proposal/ the way module for deposits: declarations and texts, no code
  deploy/               container definitions for the drone and its tools
```

The logic is written against a `Host` trait (`me`, `is_system`, `may`, `may_as_system`, `rooms`,
`get_as_system`, `query_as_system`, `ends_as_system`, `order_as_system`, `order_as_assigner`, `call_as_system`,
`fail_as_system`, `blockers_as_system`, `now`). The tests run it without a kernel.
The component implements `Host` on the kernel's connection; reads and writes of objects go through the
carrier `postzugang:system`, assignments through `postzugang:assigner`; `me`, `may` and `rooms` use the caller's connection.

## Building and checking

Builds and tests run on a build host with Rust and the target `wasm32-wasip2`
(`rustup target add wasm32-wasip2`), not on a workstation.

```sh
cd product
make all
```

| Target | What it runs |
|---|---|
| `fmt-check` | `cargo fmt --check` for the drone and for `ops` |
| `clippy` | `cargo clippy --locked --all-targets -- -D warnings` for the drone and for `postzugang-logic` |
| `test` | `test-drone` (`cargo test --locked`) and `test-module` (`cargo test --locked -p postzugang-logic` in `ops`) |
| `wasm` | `cargo build --locked --release --target wasm32-wasip2 -p postzugang-ops` in `ops` |

`make all` runs `fmt-check`, `clippy`, `test` and `wasm` in this order. The component lands at
`ops/target/wasm32-wasip2/release/postzugang_ops.wasm`.

The drone has a cargo feature `testkit` for tests without Microsoft. It is not a default. Build the
product without it.

### Packaging the module

The module is packed with the kernel's packaging tool (see "Packaging and signing" in the kernel's
module documentation). The module root is the root of the repository (it holds `i3cm/module.ts`). A tag `v<version of the module>` on `main` packs, signs and publishes the package on GitHub (`.github/workflows/ci.yml`); raise the version in `i3cm/module.ts` and `ops/Cargo.toml` together before. Every module in
the chain of `requires` must be given: `mail` requires `dms`, so `dms`, `mail` and `tasks` go in. Prerequisites: `npm ci`
in `$KERNEL/tools/typecat` and a signing key (`node $KERNEL/tools/typecat/pack.mjs keygen keys/`).

```sh
node $KERNEL/tools/typecat/pack.mjs $KERNEL/types . \
     --wasm ops/target/wasm32-wasip2/release/postzugang_ops.wasm \
     --version 0.14.1 --out dist \
     --module $KERNEL/deploy/modules/src/dms \
     --module <mail repo, package or registry entry> \
     --module <tasks repo, package or registry entry> \
     --key keys/signing.pem
```

To check the declarations only, let `typecat check $KERNEL/types` read `dms`, `mail` and this module
with the same `--module` options (see "Building against the kernel" in the kernel's module
documentation; it also runs `i3cm-server catalog check` unless `--server none` is given). This call follows the kernel's tool and has not been run as part of this
documentation.

The component is built against `i3cm:module@0.13.0`. It uses `may`, `rooms`, `ends`,
`impersonate` and `order` with `expectVersions`.
