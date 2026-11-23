# Codifa web/server edition — running it on a Linux host

Two files travel to the server:

| file | what it is |
| --- | --- |
| `codifa-server.tar.gz` | the built image (`docker save`), linux/amd64, ~159 MB |
| `install.sh` | loads it, (re)starts the container and prints the dashboard URL |

## Run it

```sh
./install.sh                 # loopback only: reach it through an SSH tunnel
./install.sh --bind 0.0.0.0  # publish on every interface (put TLS in front)
```

The script re-execs itself through `sudo` because the `saman` account on this
host is not in the `docker` group. It prints the `?token=` URL when the server
answers `/health`.

Reach a loopback-only instance from your own machine:

```sh
ssh -L 8787:127.0.0.1:8787 -p 1112 saman@62.3.41.94
# then open the printed URL locally
```

## What is inside the image

- The release binary, stripped (37 MB).
- The built renderer (`dist/`, sourcemaps stripped).
- The shipped skills and the local-models registry.
- GTK 3 / WebKitGTK 4.1 runtime plus `Xvfb`: the binary is the desktop build, so
  Tauri still initializes GTK and panics without a display. The entrypoint starts
  Xvfb and then execs `codifa serve --foreground`.

Local model weights are **not** in the image. Download them from
Settings → Local models; they land in the `/data` volume.

## State

Everything the server keeps lives in the named volume `codifa-data` mounted at
`/data`: the SQLite database, settings, the web token and downloaded models. An
image upgrade (`docker load` a newer tarball, re-run `install.sh`) keeps it.

## Security

The web surface is token-gated, but this server runs commands and reads/writes
files on the host by design. Do not publish `0.0.0.0:8787` on an untrusted
network without a TLS proxy — the token would cross the wire in clear text.
