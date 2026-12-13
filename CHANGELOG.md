# Changelog

## 1.0.0

The first release for production use.

- **Rate limits.** Each network address may start only so many sign-ins and
  account creations, so one script can no longer fill the server's memory
  and lock everyone else out. The limits fit a whole school class on one
  network. Addresses are kept only in memory, as hashes, and never logged.
  Set `NULLSIGN_ADDRESS_HEADER` behind Cloudflare (see
  [docs/deployment.md](docs/deployment.md#rate-limits)).
- Pending sign-ins and pending account creations have separate pools, so a
  flood of one can't crowd out the other.
- Requests that take longer than 30 seconds are answered with an error
  instead of holding a connection open.
- `nullsign healthcheck` and a Docker healthcheck, so `docker compose ps`
  shows `healthy` or `unhealthy`.
- `backup.sh` now stops with `backup: FAILED` if the database dump or the
  key archive fails, instead of saving an empty backup.
- Updated dependencies, including fixes for published advisories in
  `serde_json`, `p256`/`crypto-bigint`, `ed25519-dalek` and `rsa`. A weekly
  dependency audit now runs in CI.
- The Compose file defaults to the newest release (`latest`) instead of
  `edge`. Pin `NULLSIGN_VERSION=1.0.0` in `.env`.

### Upgrading from an `edge` image

1. Run `./backup.sh` and check it writes two new files.
2. Get the new `compose.yaml` and `backup.sh` (`git pull`, or download them
   again). `backup.sh` now needs `bash`.
3. In `.env`, set `NULLSIGN_VERSION=1.0.0`. Behind Cloudflare, also add
   `NULLSIGN_ADDRESS_HEADER=CF-Connecting-IP`.
4. `docker compose pull && docker compose up -d`, then check
   `docker compose ps` shows `nullsign` as `healthy`.
