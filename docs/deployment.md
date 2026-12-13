# Deploying Nullsign

Nullsign ships as one Docker Compose file. On any Linux server with Docker,
you set your domain and run `docker compose up -d`. HTTPS comes either from
the Caddy server bundled in the same file, or from a reverse proxy you
already run.

Passkeys only work over HTTPS, so pick one:

| Your server | Use |
| --- | --- |
| Plain server, nothing else listening on ports 80 and 443 | [Built-in HTTPS](#option-a-built-in-https): one extra line in `.env` |
| Already runs nginx, Nginx Proxy Manager, Traefik, Caddy or similar | [Your own reverse proxy](#option-b-your-own-reverse-proxy) |

## What you get

[`compose.yaml`](../compose.yaml) starts:

- **`db`**: PostgreSQL 16, on a private network with no internet access.
- **`nullsign`**: the service itself, listening on plain HTTP at
  `NULLSIGN_PORT` (default `127.0.0.1:8080`) for your reverse proxy. It runs as
  a non-root user with a read-only filesystem.
- **`caddy`** (only with built-in HTTPS): serves `https://<NULLSIGN_DOMAIN>`
  on ports 80 and 443 with a free, automatically renewed Let's Encrypt
  certificate. It keeps no access log.
- **`init`**: runs before the others on every start, creates the secrets the
  first time (the per-site ID key and the database password), fixes file
  permissions, and exits. It never replaces a secret that already exists.

All data lives in Docker volumes: `db`, `keys` (token-signing keys) and
`secrets`. Database migrations run automatically when Nullsign starts.

## Requirements

- A Linux server (amd64 or arm64, so a Raspberry Pi works too) with
  [Docker Engine and the Compose plugin](https://docs.docker.com/engine/install/).
- A domain or subdomain for Nullsign, for example `auth.example.com`.
  **Choose it carefully.** Every passkey is bound to it, so it can never
  change once people have accounts.
- For built-in HTTPS: the domain's DNS record pointing at the server, and
  ports 80 and 443 open to the internet. For your own proxy: a proxy that
  serves the domain over HTTPS.
- A correct clock (NTP). Login tokens are valid for minutes, so a wrong
  clock breaks sign-ins.

## Install

1. Make a folder and get the files. Either clone the repository:

   ```sh
   git clone https://github.com/MakeItGame/nullsign.git /opt/nullsign
   cd /opt/nullsign
   ```

   or download just the three files you need:

   ```sh
   mkdir -p /opt/nullsign && cd /opt/nullsign
   base=https://raw.githubusercontent.com/MakeItGame/nullsign/main
   curl -fsSLO $base/compose.yaml
   curl -fsSLO $base/backup.sh && chmod +x backup.sh
   curl -fsSL $base/.env.example -o .env
   ```

2. Edit `.env` (copy it from `.env.example` if you cloned). Set your domain:

   ```sh
   NULLSIGN_DOMAIN=auth.example.com
   ```

   Then either turn on built-in HTTPS:

   ```sh
   COMPOSE_PROFILES=https
   ```

   or, if you have your own reverse proxy, leave that line out and set the
   port it should forward to (see
   [Choosing NULLSIGN_PORT](#choosing-nullsign_port)):

   ```sh
   NULLSIGN_PORT=127.0.0.1:8080
   ```

   Optionally set
   `NULLSIGN_DISPLAY_NAME` to the name your visitors should see on the pages
   and in passkey prompts (default `Nullsign`). You can change it any time.

   Optionally set `NULLSIGN_CONTACT` to an email address or an `https://`
   page where website owners can ask you to add their site, for example
   `NULLSIGN_CONTACT=admin@example.com`. The footer then shows "Want this
   sign-in on your site?" with a link to it. Leave it out to show nothing.

3. Start it:

   ```sh
   docker compose up -d
   docker compose ps
   docker compose logs nullsign
   ```

   `db` and `nullsign` should be `healthy`, `init` `exited (0)`, and the log
   should show `nullsign listening on 0.0.0.0:8080 for
   https://auth.example.com`. With
   built-in HTTPS, `caddy` should be running too; it gets the certificate
   within a minute (`docker compose logs caddy` shows `certificate obtained
   successfully`).

4. **Back up the per-site ID key now.** Every site gets a different user ID
   for the same person, computed from this key. If it is lost, every user
   gets a new ID at every site, and sites can no longer recognize anyone.
   Print it once:

   ```sh
   docker compose run --rm --no-deps --entrypoint cat init /secrets/hmac_key
   ```

   Save the 44 characters in your password manager, or on paper, somewhere
   that isn't this server. The nightly backups include it too, but this is
   the copy that survives if everything else is lost.

## Option A: built-in HTTPS

With `COMPOSE_PROFILES=https` in `.env`, that's it. Check:

- The domain's DNS `A` (and `AAAA`, if you use IPv6) record points at this
  server.
- Ports 80 and 443 are open in your firewall or cloud provider's security
  group. Port 80 is needed for Let's Encrypt and redirects to HTTPS.
- Nothing else on the server uses ports 80 or 443.

The bundled Caddy writes no access log and switches off its request error
log (which would contain visitors' addresses). It passes the visitor's
address to Nullsign in `X-Forwarded-For`, which Nullsign uses only for rate
limits (see [Rate limits](#rate-limits)). Certificates are kept in the `caddy_data` volume and renew
by themselves.

Nullsign is still also published on `NULLSIGN_PORT` (default
`127.0.0.1:8080`, only reachable from the server itself), which is handy for
checks. Nothing else needs to change.

## Option B: your own reverse proxy

Point your proxy at Nullsign's port over plain HTTP, serve
`https://<NULLSIGN_DOMAIN>` with a valid certificate, and:

- **turn off access logging for this host.** Access logs record visitors' IP
  addresses and browsers, which Nullsign promises not to keep.
- **don't cache** anything for this host.
- don't add analytics or script injection.

Your proxy should pass the visitor's address in `X-Forwarded-For`, which
most proxies (Nginx Proxy Manager included) do by default. Nullsign uses it
only for rate limits: see [Rate limits](#rate-limits).

### Choosing NULLSIGN_PORT

`NULLSIGN_PORT` is either `port` or `address:port` on the host.

| Your proxy runs | Set `NULLSIGN_PORT` to | Proxy forwards to |
| --- | --- | --- |
| Directly on the host | `127.0.0.1:8080` (the default) | `http://127.0.0.1:8080` |
| In Docker on the same host (for example Nginx Proxy Manager) | `172.17.0.1:8080` (the host's address on Docker's default bridge, reachable from any container but not from the internet) | `http://172.17.0.1:8080` |
| On another machine | `8080` | `http://<server-ip>:8080` |

The default `127.0.0.1` is the server's own loopback address. A proxy running
in a container has its own loopback, so it **can't** reach that: use
`172.17.0.1` instead. (Inside its container Nullsign always listens on
`0.0.0.0:8080`; `NULLSIGN_PORT` only controls where Docker publishes it.)

Pick any free port instead of 8080. Ports published by Docker bypass
firewalls such as `ufw`, so with a bare `8080`, make sure your router or
cloud firewall doesn't expose it to the internet.

### Nginx Proxy Manager

Add a proxy host:

- **Details:** domain `auth.example.com`, scheme `http`, forward hostname
  the address from the table above, forward port your `NULLSIGN_PORT` port.
  Leave **Cache Assets** off. Websockets support isn't needed.
- **SSL:** request a certificate, turn on **Force SSL** and **HTTP/2**.
- **Advanced:** add

  ```nginx
  access_log off;
  ```

### nginx

```nginx
server {
    listen 443 ssl;
    http2 on;
    server_name auth.example.com;
    # ssl_certificate and ssl_certificate_key as usual

    access_log off;

    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header X-Real-IP "";
    }
}
```

### Caddy

```caddyfile
auth.example.com {
    reverse_proxy 127.0.0.1:8080 {
        header_up -X-Real-IP
    }
}
```

Caddy writes no access log unless you add a `log` directive.

### Behind Cloudflare or another CDN

That works. Set Cloudflare's SSL mode to **Full (strict)**, bypass the cache
for the Nullsign host, and turn off features that rewrite pages or inject
scripts (Rocket Loader, Email Address Obfuscation, automatic Web Analytics,
Zaraz). They break the strict content security policy.

Set `NULLSIGN_ADDRESS_HEADER=CF-Connecting-IP` in `.env`, so rate limits
see each visitor rather than Cloudflare's servers (see
[Rate limits](#rate-limits)). Only do this if Nullsign can't be reached
without going through Cloudflare, for example with Cloudflare Tunnel, or a
visitor could send that header themselves.

Also turn on **Always Use HTTPS** (SSL/TLS → Edge Certificates). Browsers
only offer passkeys on HTTPS pages, so a visit over plain `http://` fails
with a "passkeys need a secure connection" message. The page sends visitors
to `NULLSIGN_ORIGIN` when it can, but redirecting at Cloudflare is quicker
and also covers links to the API.

Keep in mind that the CDN sees every visitor's IP address and browser and
keeps its own logs. Say so on your privacy page (see
[PRIVACY.md](../PRIVACY.md) for an example).

### Rate limits

Nullsign limits how often one address may start a sign-in or create an
account, so a script can't fill its memory and lock everyone else out. The
limits are generous enough for a whole school class on one network:

| What | At once | Then |
| --- | --- | --- |
| Any request to the page's API | 300 | 10 a second |
| Starting a sign-in | 60 | 1 a second |
| Starting an account or a new passkey | 40 | 6 a minute |

Over the limit, the page says "Too many attempts from your network" and
the visitor waits a moment. Addresses are kept only in memory, as a hash
with a key that is made new at every start, and are never logged or
written anywhere. IPv6 addresses are counted per /64 network.

Nullsign needs to know where the visitor's address is:

| Your setup | `.env` |
| --- | --- |
| One reverse proxy: Nginx Proxy Manager, nginx, Caddy, or built-in HTTPS | nothing (the default, `X-Forwarded-For`, last entry) |
| Cloudflare (proxied DNS or Tunnel), with or without a proxy behind it | `NULLSIGN_ADDRESS_HEADER=CF-Connecting-IP` |
| Two proxies that both add to `X-Forwarded-For` | `NULLSIGN_XFF_DEPTH=2` |
| Nothing in front (not recommended) | `NULLSIGN_ADDRESS_HEADER=` (empty: the connection's address) |

The start-up log shows the choice, for example `rate limits use the visitor
address from x-forwarded-for (entry 1 from the right)`. If the header is
missing, the log says `ratelimit warning header=... missing` once, and
everyone shares one limit until the setting is fixed.

Keep `NULLSIGN_PORT` reachable only by your proxy (the table above does
that). Someone who could reach the port directly could send any address
they like and dodge the limits.

## Check that it works

```sh
curl https://auth.example.com/healthz                       # ok
curl https://auth.example.com/.well-known/openid-configuration
```

Open `https://auth.example.com`, create an account with a passkey, and sign
in with it.

Then check that nothing identifying is being logged:

```sh
docker compose logs | grep -E '([0-9]{1,3}\.){3}[0-9]{1,3}|Mozilla' | grep -v '0\.0\.0\.0'
```

This should print nothing. Check your reverse proxy's log folder the same
way.

## Adding sites

The admin commands are built into the same program. Run them in the running
container:

```sh
docker compose exec nullsign nullsign help
docker compose exec nullsign nullsign site add --name "Example" \
  --redirect-uri https://example.com/auth/callback
docker compose exec nullsign nullsign site list
```

What to ask site owners for, and how they connect, is in
[connect-a-site.md](connect-a-site.md).

## Privacy checklist

| Layer | Could log | In this setup |
| --- | --- | --- |
| Nullsign | Event names and outcomes only, by design | Nothing to configure |
| PostgreSQL | Connection details | `log_connections`, `log_disconnections` and `log_hostname` are off, and only Nullsign can reach it |
| Docker | Container output | `local` log driver, 3 × 5 MB per container |
| Built-in Caddy | Visitor IPs, browsers, URLs | No access log, error log off, forwarded IP headers removed |
| Your own reverse proxy | Visitor IPs, browsers, URLs | **Turn access logs off** for this host |
| CDN, if any | Everything about the connection | Out of your control: disclose it |

Don't add an error-reporting service, analytics or a logging sidecar.

## Backups

[`backup.sh`](../backup.sh), next to `compose.yaml`, writes two encrypted
files a day:

- `nullsign-db-YYYY-MM-DD.dump.age`: the whole database
- `nullsign-keys-YYYY-MM-DD.tar.age`: the signing keys and the secrets,
  including the per-site ID key

and deletes those older than `BACKUP_KEEP_DAYS` (14 by default).

Backups are encrypted with [age](https://age-encryption.org) to a public key.
Keep the private key **off the server**, so a stolen server or backup drive
doesn't expose the backups.

1. On your own computer: `age-keygen -o nullsign-backup-key.txt`. Store that file
   in your password manager. It prints a public key starting with `age1`.
2. On the server: install age (`apt install age`), then set
   `BACKUP_AGE_RECIPIENT` to that public key and `BACKUP_DIR` in `.env`.
3. Run it once by hand, then from root's crontab (`sudo crontab -e`):

   ```
   30 3 * * * /opt/nullsign/backup.sh
   ```

If a dump fails (for example the database is down), the script stops with
`backup: FAILED`, leaves no half-written file, and keeps the old backups.
Cron mails that to root if mail is set up; otherwise check now and then
that new files appear.

Copy the backups off the server regularly. They are encrypted, so any
storage will do.

**Test a restore once**, on another machine or in a scratch folder, so you
know the backups and your private key really work before you need them.

### Restoring

On the new server, put `compose.yaml` and `.env` in place but don't start
anything yet. With the backup files and `nullsign-backup-key.txt` in the folder:

```sh
# 1. Keys and secrets
age -d -i nullsign-backup-key.txt nullsign-keys-YYYY-MM-DD.tar.age \
  | docker compose run --rm --no-deps -T --entrypoint tar init -C / -xpf -

# 2. Database
docker compose up -d --wait db
age -d -i nullsign-backup-key.txt nullsign-db-YYYY-MM-DD.dump.age \
  | docker compose exec -T db pg_restore -U nullsign -d nullsign --clean --if-exists

# 3. Everything else
docker compose up -d

shred -u nullsign-backup-key.txt
```

If only the per-site ID key is lost and no backup has it, restore it from
your offline copy before starting Nullsign:

```sh
echo 'PASTE-THE-44-CHARACTERS' \
  | docker compose run --rm --no-deps -T --entrypoint sh init -c 'cat > /secrets/hmac_key'
docker compose up -d
```

## Upgrades

```sh
cd /opt/nullsign
./backup.sh
docker compose pull
docker compose up -d
docker compose logs --tail 20 nullsign
```

If you cloned the repository, `git pull` first to get the latest
`compose.yaml`. If you downloaded it, download it again.

Image tags:

| Tag | Meaning |
| --- | --- |
| `latest` | Newest release (the default) |
| `1.0.0`, `1.0` | One release, or the newest `1.0.x` |
| `edge` | Newest build of `main`, for testing |
| `sha-1a2b3c4` | One specific commit |

Set `NULLSIGN_VERSION` in `.env` to pin a release, for example
`NULLSIGN_VERSION=1.0.0`, so nothing changes until you decide. What changed
in each release is in [CHANGELOG.md](../CHANGELOG.md).

To check which version is running:

```sh
docker compose images nullsign
``` Migrations only move forward: to go back to an older version,
restore the backup you took before upgrading.

**PostgreSQL major versions** (16 to 17) need a dump and restore: take a
backup, `docker compose down`, remove the database volume with
`docker volume rm nullsign_db`, change both `postgres:16-alpine` lines in
`compose.yaml`, then restore the database as above.

### Rotating the token-signing key

```sh
docker compose exec nullsign nullsign rotate-signing-key
docker compose restart nullsign
```

Old keys keep being published, so tokens already issued stay valid.
**Never** replace the per-site ID key or change `NULLSIGN_DOMAIN` once people
have accounts.

## Building the image yourself

The published image is `ghcr.io/makeitgame/nullsign` for amd64 and arm64.
To build from source instead, clone the repository and run:

```sh
docker compose build
docker compose up -d
```

## Troubleshooting

| Symptom | Check |
| --- | --- |
| `set NULLSIGN_DOMAIN in .env` | `.env` is missing or isn't next to `compose.yaml`. |
| `nullsign` restarts in a loop, or shows `unhealthy` | `docker compose logs nullsign`. |
| Visitors see "Too many attempts from your network" | Check the start-up log line about rate limits and [Rate limits](#rate-limits). If everyone is limited together, the address header is wrong. |
| Built-in HTTPS: no certificate, or the browser warns | `docker compose logs caddy`. Usually DNS doesn't point at the server yet, or port 80 or 443 is blocked or already in use. |
| `502 Bad Gateway` from your proxy | The proxy can't reach `NULLSIGN_PORT`. If the proxy runs in Docker, `127.0.0.1` is the proxy container itself: see [Choosing NULLSIGN_PORT](#choosing-nullsign_port). |
| The passkey prompt fails with a security error | The page must be opened at exactly `https://<NULLSIGN_DOMAIN>`. |
| Sites report "token not yet valid" or "expired" | The server's clock (`timedatectl`). |
| Pages look broken | Something in front is rewriting pages or caching them. |

## Files

| File | Purpose |
| --- | --- |
| [`compose.yaml`](../compose.yaml) | Everything Nullsign needs to run |
| [`.env.example`](../.env.example) | Settings template for `.env` |
| [`backup.sh`](../backup.sh) | Nightly encrypted backup |
| [`Dockerfile`](../Dockerfile) | Builds the image: cross-compiled Rust, distroless runtime, non-root user |
| [`.github/workflows/image.yml`](../.github/workflows/image.yml) | Builds the image on pull requests and publishes it from `main` and version tags |
