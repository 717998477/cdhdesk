# Deployment: relay server and web console

[← Back to README](../README.md) · [简体中文](deploy.zh-CN.md)

## Relay server

The server listens on **UDP 4433**. On first start it generates a self-signed certificate in the `data/` directory next to `docker-compose.yml`. **Keep that directory**: clients recognise the server by the certificate's fingerprint, and it holds the SQLite database with the hosts' fixed control codes (`airhand.db`, plus its `-wal` / `-shm` files while the server runs). Every host that keeps its code (the desktop client with its `config.toml`, Android) gets the same code back from it, however long it has been offline.

Upgrade the clients, web console service and relay together. All use signaling v10 and send video on one QUIC stream per frame. [Frame streams and reference invalidation](architecture.md#frame-streams-and-reference-invalidation)

**Dual-stack candidates**: the relay now listens on both IPv4 and IPv6 by default. Check firewall rules for both, or set `AIRHAND_LISTEN=0.0.0.0:4433` for IPv4 only. To discover both public mappings, configure clients with a relay hostname that has A and AAAA records. UDP on both families must reach the same relay with the same certificate. Check that Docker networking or UDP proxies preserve source IPs and ports; publishing a port alone may not preserve IPv6 sources. With an IP literal, a single-stack network or an unreachable second family, clients keep the original mapping and local interface candidates. No third-party STUN service is contacted.

On its first start a newer server upgrades `airhand.db` to a new format (a table of retired control codes was added); older servers then refuse to open it and won't start. Back up the `data/` directory before upgrading, and restore the backup if you need to go back (and pin the old version with `AIRHAND_VERSION`, see [Images and upgrades](#images-and-upgrades)).

Environment variables (see `docker-compose.yml`):

| Variable | Default | Description |
|---|---|---|
| `AIRHAND_LISTEN` | `[::]:4433` | Dual-stack UDP. If unset and dual stack is unavailable, falls back to `0.0.0.0:4433` |
| `AIRHAND_CERT` / `AIRHAND_KEY` | `data/cert.pem` / `data/key.pem` next to the server binary (`/data/cert.pem` / `/data/key.pem` in the Docker image) | Certificate paths; generated automatically if missing; the `data/` folder is created if it doesn't exist |
| `AIRHAND_CERT_NAMES` | `airhand,localhost` | SANs written into an auto-generated certificate |
| `AIRHAND_DB` | `airhand.db` next to the certificate (by default `data/airhand.db` next to the server binary) | SQLite database with the fixed control codes (code, hash of the host's secret, last seen) and the retired ones (codes their hosts changed: code, when it was retired). Without it, codes of hosts that are offline could go to other hosts (a host still gets its code back if nobody took it), and changed codes could be taken back. If it can't be opened, or was written by a newer server, the server doesn't start and logs an error (rather than handing codes out again from an empty table) |
| `AIRHAND_MAX_SESSIONS` | `4` | Max simultaneous controllers per host |
| `AIRHAND_MAX_CONNS_PER_IP` | `128` | Max simultaneous connections per IPv4 address / IPv6 /64 (a web console uses one per browser tab; raise it if many hosts share one public IP) |
| `AIRHAND_NEW_CODES_PER_IP` | `30` | Max fresh control codes per IPv4 address / IPv6 /48 per 10 minutes (getting an existing code back doesn't count) |
| `AIRHAND_CONNECTS_PER_MINUTE` | `6` | Max connections per minute from one IPv4 address / IPv6 /64 to the same host (never lower than `AIRHAND_MAX_SESSIONS`; raise it if many controllers behind one public IP connect to the same host) |
| `AIRHAND_MAX_FILE_SIZE` | `50MiB` | Clipboard file transfer: the most one paste may send through the relay (`512KiB`, `2GiB` or a byte count; `0`: the relay carries no files; `unlimited`: no limit). Doesn't apply while the two ends have a direct path. The server only sees ciphertext and enforces it per stream: it's a resource limit, not a security boundary |
| `RUST_LOG` | `info` | Log level |

The image (`ghcr.io/sqlpxc/airhand-server`, see [Images and upgrades](#images-and-upgrades)) is based on distroless and is about 28 MB. It runs as root inside the container, so the bind-mounted `data/` is writable whoever owns it (Docker creates it as root if it doesn't exist). On a Linux host with rootful Docker, the files the server creates there belong to root: use `sudo` to read, back up or delete them.

**UDP buffers**: the server sets its socket's send and receive buffers to 8 MiB (the system default is only about 208 KB, which a burst of video at a few tens of Mbps fills up, dropping whole batches of packets: stutter and latency spikes). The Linux kernel silently caps anything above `net.core.rmem_max` / `wmem_max` (this can't be changed from inside the container; set it on the host), and the server logs a warning at startup when that happens:

```bash
sudo sysctl -w net.core.rmem_max=8388608 net.core.wmem_max=8388608
# to keep it after a reboot:
echo -e 'net.core.rmem_max=8388608\nnet.core.wmem_max=8388608' | sudo tee /etc/sysctl.d/90-airhand.conf
```

## Web console (Docker)

The controller can also run in a container: start it with Docker Compose and open one port in a browser to get the console, with nothing to install or build on the computer you control from. It's the same console as the desktop one (several sessions, multi-screen overview, quality, sound, clipboard…); the computers being controlled still run the Airhand client.

```bash
cd web
AIRHAND_SERVER=relay.example.com:4433 AIRHAND_SERVER_FP=<relay certificate fingerprint> docker compose up -d
# or: cp .env.example .env, edit it, then just docker compose up -d
```

Then open it in a browser:

- On the computer running the container: `http://localhost:8080`
- From other computers: `https://<this computer's address>:8080`

The same port speaks both HTTP and HTTPS. Browsers only offer WebCodecs video decoding on secure pages (HTTPS or localhost), so use https:// from other computers (opened over http://, the page links you to the https address). The certificate is a self-signed one generated on first start and kept in `web/data/` (a bind mount; keep that directory so the browser doesn't warn again); the first time, the browser warns about it, and you continue to the site. Needs Chrome / Edge, Safari 16.4+ or Firefox 130+.

Environment variables (see `web/docker-compose.yml` and `web/.env.example`):

| Variable | Default | Description |
|---|---|---|
| `AIRHAND_SERVER` | (required) | Relay server address `host:port` |
| `AIRHAND_SERVER_FP` | empty | Relay certificate fingerprint. Empty means the relay's certificate is remembered on the first connection (`data/server-trust.txt`) and a different one is refused later; delete that file if the relay really gets a new certificate |
| `AIRHAND_NAME` | `Airhand Web` | The name shown in the host's tray under who is controlling it |
| `AIRHAND_WEB_IDENTITY` | `controller-key.txt` next to `AIRHAND_WEB_CERT` (`/data/controller-key.txt` in the image) | The web console's end-to-end identity (one private key shared by all tabs, file mode 600). Computers paired with the web console recognize it by this key; without a place to keep it the key lives in memory and every restart needs pairing again. End-to-end encryption ends at the web console, so the machine running it can see the picture (see [Security](security.md#end-to-end-encryption)) |
| `AIRHAND_WEB_PASSWORD` | empty | Access password: the browser shows a login prompt, any user name works. Empty means anyone who can reach the port can use the console (connecting to a computer still needs its control code) |
| `AIRHAND_WEB_PORT` | `8080` | Port published on the Docker host |
| `AIRHAND_VERSION` | `latest` | Image version to run (see [Images and upgrades](#images-and-upgrades)) |
| `AIRHAND_WEB_CERT_NAMES` | `localhost` | Names / IPs written into the generated HTTPS certificate (comma-separated). List the address you actually use if you want the OS to trust the certificate |
| `AIRHAND_WEB_CERT` / `AIRHAND_WEB_KEY` | `/data/cert.pem` / `/data/key.pem` | HTTPS certificate paths; to use your own certificate, put it in `web/data/` (or change these paths) |
| `RUST_LOG` | `info` | Log level |

- Each browser tab is a separate console with its own connection to the relay; closing or reloading the tab disconnects its sessions (the browser asks first while there are sessions). If the connection to the web service drops, the page reconnects and the sessions resume on their own
- Frames are acknowledged only once the browser has them, so the host's in-flight control covers the service-to-browser link too, and a slow link there doesn't make frames pile up. The latency in the toolbar is the service-host round trip plus the browser-service round trip, so run the service close to the browser (on the same LAN, for example)
- The clipboard is the browser's: text copied on the remote computer is written to this computer's clipboard (while the page is in front); text copied here is sent when you come back to the page, which needs the browser's permission to read the clipboard (Chrome / Edge ask the first time). Firefox doesn't let pages read the clipboard on their own, so there it only syncs from the remote side
- Outside fullscreen the browser keeps some shortcuts (Ctrl+W, Ctrl+T…) for itself; in fullscreen Chrome / Edge lock the keyboard, so the Win key, Alt+Tab and the like go to the remote computer
- Behind a reverse proxy (for your own domain and certificate): proxy to the container's `http://…:8080`, forward WebSockets (`/ws`) and keep the `Host` header (or set `X-Forwarded-Host`), otherwise the WebSocket is rejected as cross-site. A sub-path works too
- The image (`ghcr.io/sqlpxc/airhand-web`) is based on distroless, runs as root inside the container (like the relay's, so the bind-mounted `web/data/` is writable whoever owns it; with rootful Docker the files in it belong to root on the host), and is about 30 MB. It only needs outbound UDP (to the relay) and this one inbound TCP port

## Images and upgrades

Every release also publishes the Docker images of the relay server and the web console to the GitHub Container Registry, for linux/amd64 and linux/arm64:

| Image | For |
|---|---|
| `ghcr.io/sqlpxc/airhand-server` | Relay server (`docker-compose.yml`) |
| `ghcr.io/sqlpxc/airhand-web` | Web console (`web/docker-compose.yml`) |

Every release is tagged with its version (`0.4.2`; pre-releases `0.4.2-rc.1`); stable releases also move the minor-version tag (such as `0.4`) and `latest`.

Both Compose files use `latest`, the newest stable release, by default. `docker compose up -d` pulls the image if it isn't on the machine yet, and builds it from source only if the pull fails (for example, when there's no published image for this platform); an image already on the machine is used as is and never updated on its own.

- **Upgrade**:

  ```bash
  docker compose pull     # fetch the newest image
  docker compose up -d    # recreate the container from it; the certificates and database in data/ are kept
  ```

  Back up the relay's `data/` first (a newer server may upgrade the database format, see [Relay server](#relay-server)). Upgrade the clients, web console and relay together
- **Pin a version**: put `AIRHAND_VERSION=0.4.2` in a `.env` file next to the Compose file (the repository root for the relay, `web/.env` for the web console). All `docker compose` commands then use that version, and `docker compose pull` doesn't move past it. To upgrade, change the version and run the two commands above; to go back, change it back to the old version (and, for the relay, restore the `data/` backup from before the upgrade)
- **Build from source** (you changed the code, or want changes that aren't released yet): `docker compose up -d --build`. The built image gets the same name as above, so a later `docker compose pull` replaces it with the published one
- Without Compose, run the image directly, e.g. the relay (pass environment variables with `-e`):

  ```bash
  docker run -d --name airhand-server --restart unless-stopped \
    -p 4433:4433/udp -v "$PWD/data:/data" ghcr.io/sqlpxc/airhand-server:latest
  ```
