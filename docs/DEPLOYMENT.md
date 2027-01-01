# Deployment

Two separate products:

| Product | What it is | Contains |
|---|---|---|
| **Fenrir Media Server** | Docker image for the NAS | database, accounts, scanning, streaming, browser player and admin |
| **Fenrir** | client download for PCs and devices | browsing and playback only: no server, database, scanner or server mode |

## NAS: use the published image
CI publishes `ghcr.io/rackoy06/fenrir-server` (x86-64) after the tests pass.
Nothing is compiled on the NAS. Once the package is public (package settings on
GitHub, Change visibility) no sign-in is needed: start at step 3.

While it is still private:
1. On GitHub: Settings, Developer settings, Personal access tokens, **Tokens
   (classic)**. Create one with only `read:packages` and an expiry date.
2. On the NAS: `sudo docker login ghcr.io -u Rackoy06`, pasting the token at the
   password prompt.

Then:
3. Make a folder for Fenrir containing [compose.nas.yaml](../deploy/compose.nas.yaml)
   as `compose.yaml`.
4. Put `MEDIA_PATH=` and `FENRIR_BIND_IP=` (the NAS LAN address) in a `.env`
   file beside it, then `sudo docker compose up -d`.
5. `sudo docker logs fenrir` shows the setup code. Open `http://<NAS address>:8940`.

Update with `sudo docker compose pull && sudo docker compose up -d`.

## Build from source with Docker Compose
1. `MEDIA_PATH=/mnt/tank/media FENRIR_BIND_IP=192.168.x.y docker compose -f deploy/compose.yaml up -d --build`
2. Read the setup code with `docker logs fenrir`, then open port 8940.
3. Add a library with a path **inside the container**, for example `/media/anime`.

`PUID`/`PGID` default to 568 (TrueNAS `apps`), as in a linuxserver-style Plex
service. The container creates and takes ownership of its config folder, then
runs the server as that user. That user needs read access to the media. The
mount is read-only, so Fenrir cannot change it.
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
