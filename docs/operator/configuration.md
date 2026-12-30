# Configuration

The stack under `deploy/mandant` reads a file `.env`; the drone reads environment variables at start. The background is in the [operator guide](README.md).

Some names are German: `PZ_KERN` (kernel), `PZ_KERN_NETZ` (kernel network), `PZ_PROJEKT` (project), `PZ_WERKZEUG_NETZ` and `PZ_WERKZEUG_BEREICH` (tool network and its address range), `PZ_AUSGANG_IP` (address of `ausgang`, the exit), `./geheim` (secrets), `mandant` (tenant).

## Variables of the stack under `deploy/mandant`

The file `.env` next to `compose.yaml` sets the stack of one tenant.

| Variable | Required | Meaning |
|---|---|---|
| `PZ_PROJEKT` | no (default `pz`) | Name of the compose project, one per tenant. |
| `PZ_KERN` | yes | Address of the kernel as the drone sees it, for example `http://kern:8480`. |
| `PZ_KERN_NETZ` | yes | Existing network in which the kernel is reachable under that name. Only the drone is attached to it. |
| `PZ_DAVMAIL_IMAGE` | yes | DavMail image with digest. |
| `PZ_RUNNER` | yes | Path of the i3cm-runner on the host; mounted read-only into both tools. |
| `PZ_IMAGE` | no | Published image of the drone with digest, `ghcr.io/i3cm-org/i3cm-postzugang-drone@sha256:…`; check its signature first (`deploy/mandant/README.md`). Without it the stack uses the image you build yourself. |
| `PZ_VERSION` | no (default `lokal`) | Tag of the image you build yourself; without effect when `PZ_IMAGE` is set. |
| `PZ_NGINX_IMAGE` | no (default `nginx:alpine`) | Image of `ausgang`. |
| `PZ_WERKZEUG_NETZ`, `PZ_WERKZEUG_BEREICH`, `PZ_AUSGANG_IP` | no | Subnet of the tool network, range for dynamic addresses and fixed address of `ausgang`. Set them when the networks of several tenants on one host must not overlap. |
| `PZ_STORE_NEW` | no | Passed to the drone, see below. |
| `PZ_DEPOSIT` | no | Passed to the drone, see below. Earlier versions of `compose.yaml` did not pass it: check the log of the drone for the start line `PZ_DEPOSIT=off, no drafts are deposited`. |

A variable of the drone that is not in this table does not reach it from `.env`. Enter it in `compose.yaml` at the service `drohne` under `environment`.

The token of the drone account and the secret lie as files in `./geheim` (`kern_token`, `pz_secret`, mode 400, owner 10001); `einrichten.sh` creates them. `egress.conf` holds the list of names `ausgang` lets through.

## Environment variables of the drone

The drone reads its configuration from the environment at start. If a required value is missing, it exits with code 2 and a message.

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `PZ_KERN` | yes | – | Base address of the kernel, such as `http://kern:8480`. |
| `PZ_KERN_TOKEN_FILE` | yes | – | File with the token of the drone account. Whitespace at the edges does not count. |
| `PZ_SECRET_FILE` | yes | – | File with the secret of the drone, at least 32 bytes. The content counts byte by byte. |
| `PZ_SECRET_OLD_FILE` | no | – | File with the previous secret, only during a rotation. |
| `PZ_STORE` | no | `/data/pz-store` | Path of the store. |
| `PZ_STORE_NEW` | no | – | `1` allows creating a missing store anew although there already was one. Set it only after a deliberate loss, then remove it again. |
| `PZ_SIGNIN_RUNNER` | yes | – | Address of the runner in `signin`, such as `http://signin:8700`. |
| `PZ_SIGNIN_IMAP` | yes | – | IMAP address of `signin`, such as `signin:1143`. |
| `PZ_WORK_RUNNER` | yes | – | Address of the runner in `work`. |
| `PZ_WORK_IMAP` | yes | – | IMAP address of `work`, such as `work:1143`. |
| `PZ_DAVMAIL` | no | `/davmail/entrypoint.sh` | Start command of DavMail in the image. Absolute path of letters, digits, `/`, `.`, `_`, `-`. The drone checks the pattern only on first use. |
| `PZ_WORKDIR` | no | `/work/pz` | Working directory in both tools, on the tmpfs. Same pattern as `PZ_DAVMAIL`. |
| `PZ_IDLE_MINUTES` | no | `20` | Idle time in minutes after which `work` ends. `0` means never. Fetching uses `work` about every 5 minutes; with one connected connection the idle time is therefore never reached. |
| `PZ_IDLE_MAX` | no | `240` | Upper limit for `PZ_IDLE_MINUTES`. The drone caps larger values. |
| `PZ_POLL` | no | `15` | Interval of the cycles in seconds. |
| `PZ_DEPOSIT` | no | – | `off`: the drone deposits no drafts, does not look for drafts folders and does not need the profile `mail-imap-proposal:depositor`. It says so at start. Any value other than empty or `off` is an error, and the drone does not start. |

Notes:

- An empty variable `PZ_SECRET_FILE` or `PZ_SECRET_OLD_FILE` counts as not set. An empty file is a secret that is too short; the drone exits with code 2.
- If the token file of the drone account is unreadable or empty, the drone reports "PZ_KERN und PZ_KERN_TOKEN_FILE fehlen" (`PZ_KERN` and `PZ_KERN_TOKEN_FILE` are missing), not a file error.
- An invalid value in `PZ_DAVMAIL` or `PZ_WORKDIR` lets the drone start. It shows only later: at the sign-in as `drone/pz.template`, at the deposit as `drone/pz.work_start`.
- The drone silently replaces unreadable numbers with the default.
- At start the drone asks the kernel once for the name of the tenant. The name is in the notice mail. After a rename, restart the drone. If the drone does not reach the kernel at start, the name stays empty; the notice mail then says "(unbekannt)" (unknown).
- Do not set `PZ_MODE`. The value `lan` starts an older operating mode with a page without sign-in. It does not belong in operation.
- `PZ_PLAIN_IMAP` and `PZ_CRED_…` serve only test mailboxes with a password. In operation they stay unset.

The drone reports one line at start. It begins with `i3cm-postzugang` and the version and ends with `Mandant <name>` (tenant). If there is no name, the drone did not reach the kernel at start. Restart it before people sign in.

