# Deployment

Two separate products:

| Product | What it is | Contains |
|---|---|---|
| **Fenrir Media Server** | Docker image for the NAS | database, accounts, scanning, streaming, browser player and admin |
| **Fenrir** | client download for PCs and devices | browsing and playback only: no server, database, scanner or server mode |

## NAS: use the published image
CI publishes `ghcr.io/rackoy06/fenrir-server` (x86-64) after the tests pass.
Nothing is compiled on the NAS, and no sign-in is needed to download it.

1. Make a folder for Fenrir containing [compose.nas.yaml](../deploy/compose.nas.yaml)
   as `compose.yaml`.
2. Put `MEDIA_PATH=` and `FENRIR_BIND_IP=` (the NAS LAN address) in a `.env`
   file beside it, then `sudo docker compose up -d`.
3. Open `http://<NAS address>:8940` straight away and create your account: the
   first account created is the administrator.

Update with `sudo docker compose pull && sudo docker compose up -d`.

## Build from source with Docker Compose
1. `MEDIA_PATH=/mnt/tank/media FENRIR_BIND_IP=192.168.x.y docker compose -f deploy/compose.yaml up -d --build`
2. Open port 8940 and create the administrator account.
3. In Settings, give each library a folder **inside the container**, for example
   `/media/anime`.

`PUID`/`PGID` default to 568 (TrueNAS `apps`), as in a linuxserver-style Plex
service. The container creates and takes ownership of its config folder, then
runs the server as that user. That user needs read access to the media. The
mount is read-only, so Fenrir cannot change it.
Bridge networking is used; local discovery (not built yet) may need host mode.

## Posters and descriptions
Published images include a TMDB key, so nothing needs setting up. To use your
own free key, paste it into **Settings**, or set `FENRIR_TMDB_KEY`. The server
needs to reach `api.themoviedb.org` and `image.tmdb.org`; only file and folder
names are sent, as search terms. Posters are kept in `/config/artwork`.

When building yourself, pass a key with
`docker build --secret id=tmdb_key,env=TMDB_API_KEY -f deploy/Dockerfile .`

## Shoko (optional, anime)
Settings, then **Edit** on the Anime library: enter Shoko's address (the NAS
address and port 8111, not `localhost`), username and password. The password is
not stored; Shoko issues Fenrir an API key, which appears in Shoko's list of
devices as "Fenrir". Fenrir only reads from Shoko. Files are matched by name and
size, so Shoko and Fenrir may mount the media under different paths.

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

## Graphics hardware (optional)

Fenrir converts the picture only when a device cannot decode it, and uses the
processor unless it finds graphics hardware. For Intel or AMD, add this to the
service:

```yaml
    devices:
      - /dev/dri:/dev/dri
```

Nothing else needs setting; Fenrir tries what it finds and uses what works.
Leave the lines out if the machine has no `/dev/dri`, or the container will not
start.

