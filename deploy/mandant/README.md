# Postzugang per tenant: stack for operation

Drone, tools `signin` and `work`, and `ausgang`, the way out to Microsoft only. Background and terms are in
`../../docs/operator/README.md`; the variables are in `../../docs/operator/configuration.md`.

Some names in this stack are German: `mandant` (tenant), `geheim` (secret), `einrichten` (set up), `pruefen` (check), `ausgang` (exit), `draussen` (outside), `werkzeuge` (tools), `kern` (kernel), `drohne` (drone, the service of the drone), `daten` (data, its volume).

## Files

| File | Purpose |
|---|---|
| `compose.yaml` | the stack, one compose project per tenant |
| `Dockerfile` | image of the drone if you build it yourself; fails if the program was built with the test kit |
| `egress.conf` | `ausgang`: TLS only to `login.microsoftonline.com` and `graph.microsoft.com`, recognised by SNI, not broken open |
| `einrichten.sh` | creates the secrets (secret from `/dev/urandom`, copies the token of the drone account) |
| `pruefen.sh` | checks the isolation without contacting Microsoft |
| `clienthello.py` | helper of `pruefen.sh`: writes a TLS ClientHello for a given name |

## Commissioning

1. Choose the image of the drone.
   - **Published image** (amd64 and arm64): take the digest from the run of the workflow `image` for the tag `drone-v<version>`, or ask the registry for it, and check the signature with [cosign](https://github.com/sigstore/cosign) and the key `../cosign.pub`:

     ```sh
     cosign verify --key ../cosign.pub --insecure-ignore-tlog=true ghcr.io/i3cm-org/i3cm-postzugang-drone@sha256:<digest>
     ```

     The images are signed with cosign 2. The option is needed because the signatures are in no public transparency log. Put the checked reference, with its digest, into `.env` as `PZ_IMAGE`.
   - **Your own build:** build the program without the test kit (`cargo build --release`) and put it as `i3cm-postzugang` next to `Dockerfile`. Leave `PZ_IMAGE` unset.
2. Create `.env`:
   - `PZ_PROJEKT` (name per tenant; default `pz`);
   - `PZ_KERN` (for example `http://kern:8480`);
   - `PZ_KERN_NETZ` (network in which the kernel is reachable under that name);
   - `PZ_DAVMAIL_IMAGE` (DavMail image with digest);
   - `PZ_RUNNER` (path of the runner on the host).

   Optionally `PZ_WERKZEUG_NETZ`, `PZ_WERKZEUG_BEREICH`, `PZ_AUSGANG_IP`, if the networks of several tenants on one host must not overlap.
3. `sh einrichten.sh PATH_TO_THE_TOKEN_OF_THE_DRONE` (account with `postzugang:signer`, `mail:fetcher` and `mail-imap-proposal:depositor`, each assigned without a room).
4. With the published image: `docker compose pull drohne && docker compose up -d --no-build`. With your own build: `docker compose build && docker compose up -d`.
5. `sh pruefen.sh <project>`: every line `OK`.

## What the stack ensures

- **Host:** it has no address in the tool network (`inhibit_ipv4`). From the host neither runner nor IMAP is reachable.
- **Tools:** they have no way out of their own. The two Microsoft names point to `ausgang` through `extra_hosts`. Every other name is closed there and logged.
- **Drone:**
  - It runs as user 10001, without capabilities, with a read-only file system.
  - Its only volume is the store. The fetch progress per connection lies there too, without contents and without tokens.
  - On stop it retrieves the tokens (grace period 5 minutes).
- **Kernel:** the path to the kernel has no TLS and runs only through the network `PZ_KERN_NETZ` on the same host. If the kernel runs on another host, put a TLS endpoint in front of it. The drone itself speaks no TLS.
