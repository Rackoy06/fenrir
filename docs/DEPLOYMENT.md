# Deployment

Two separate products:

| Product | What it is | Contains |
|---|---|---|
| **Fenrir Media Server** | Docker image for the NAS | database, accounts, scanning, streaming, browser player and admin |
| **Fenrir** | client download for PCs and devices | browsing and playback only: no server, database, scanner or server mode |

## Server with Docker Compose (not yet tested: see KNOWN_ISSUES)
1. Create the config directory and give it to the container user:
   `mkdir -p deploy/configs/fenrir && chown ${PUID:-568}:${PGID:-568} deploy/configs/fenrir`
2. `MEDIA_PATH=/mnt/tank/media FENRIR_BIND_IP=192.168.x.y docker compose -f deploy/compose.yaml up -d --build`
3. Read the setup code with `docker logs fenrir`, then open port 8940.
4. Add a library with a path **inside the container**, for example `/media/anime`.

`PUID`/`PGID` default to 568 (TrueNAS `apps`), matching a linuxserver-style
Plex service; here they set the container user directly. That user needs read
access to the media. The mount is read-only, so Fenrir cannot change it.
Bridge networking is used; local discovery (not built yet) may need host mode.

## Server from source
`cargo run --release -p fenrir-server` (listens on 127.0.0.1:8940).
Settings: `FENRIR_DATA`, `FENRIR_BIND`, `FENRIR_WEB_DIR`.

## Client from source
`cargo build --release -p fenrir-ui --features desktop` produces `fenrir`.

## iPhone and iPad
Open the server address in Safari, then Share, **Add to Home Screen**. It opens
full screen like an app.

## Automated checks
`.github/workflows/ci.yml` builds the image, runs it with read-only synthetic
media, and drives the browser player against it.

## Backup
Stop the server and copy the whole config directory. Restore by copying it back.
