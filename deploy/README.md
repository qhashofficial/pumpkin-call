# Running the public server

For Ubuntu 24.04 with nginx and certbot. The address stands in one place, `server_name` in `nginx.conf`.

| File | What it does |
| --- | --- |
| `pumpkin-call.socket` | opens the Unix socket nginx talks to |
| `pumpkin-call.service` | the server: no network, no write access, at most 4 GB and one core |
| `pumpkin-call-fetch.service`, `.timer` | runs `fetch.sh` every two minutes |
| `pumpkin-call-wake.service`, `.timer` | runs `wake.sh` every 15 minutes |
| `fetch.sh` | downloads the `data` branch, checks every graph and call map, then switches to it |
| `wake.sh` | starts the workflows Index and Probe on GitHub |
| `nginx.conf` | certificate, rate limits, four addresses, no access log |

## Install

Point the name at the machine first. Then, in this directory, with the binary of the release next to these files:

```
# The program
version=$(./pumpkin-call --version | cut -d ' ' -f 2)
sudo install -Dt "/opt/pumpkin-call/$version" pumpkin-call fetch.sh wake.sh
sudo ln -sfn "$version" /opt/pumpkin-call/current

# The graphs
sudo useradd --system --home-dir /nonexistent --shell /usr/sbin/nologin pumpkin-call
sudo install -m 644 -t /etc/systemd/system pumpkin-call*.service pumpkin-call*.socket pumpkin-call*.timer
sudo systemctl daemon-reload
sudo systemctl start pumpkin-call-fetch.service

# The server
sudo systemctl enable --now pumpkin-call.socket pumpkin-call.service pumpkin-call-fetch.timer
sudo curl --unix-socket /run/pumpkin-call/http.sock http://localhost/status.json
```

The certificate. nginx needs one to start, so the first version of the site has only the part for Let's Encrypt:

```
name=$(sed -n 's/^ *server_name \(.*\);/\1/p' nginx.conf)
site=/etc/nginx/sites-available/pumpkin-call
sudo mkdir -p /var/www/pumpkin-call
sed '/ssl\|https/d' nginx.conf | sudo tee "$site" > /dev/null
sudo ln -s "$site" /etc/nginx/sites-enabled/
sudo nginx -t && sudo systemctl reload nginx
sudo certbot certonly --webroot --webroot-path /var/www/pumpkin-call --cert-name pumpkin-call \
  --deploy-hook 'systemctl reload nginx' -d "$name"
sudo install -m 644 nginx.conf "$site"
sudo nginx -t && sudo systemctl reload nginx
```

Check it from another machine: `scripts/verify.sh "https://$name/v1"`.

Always run `nginx -t` before a reload. A broken file stops every site on the machine at its next start.

## Start the workflows on time

GitHub starts the runs of a schedule hours late. This machine can start them every 15 minutes. It needs a [fine-grained token](https://github.com/settings/personal-access-tokens/new) for this repository only, with the permission Actions set to read and write. The token can start and stop workflows, but not change the code. Paste it when this asks for it:

```
sudo install -d -m 700 /etc/pumpkin-call
sudo bash -c 'umask 077; read -rsp "Token: " token; echo "$token" > /etc/pumpkin-call/github-token'
sudo systemctl enable --now pumpkin-call-wake.timer
```

`journalctl -u pumpkin-call-wake` says why GitHub refused, for example because the token has expired.

## Update

Check the download with `gh attestation verify`. Then install the program as above, under its new version, and restart the server:

```
sudo systemctl restart pumpkin-call.service
```

The socket stays open, so requests wait for the new process.

A version with the tool `calls` also serves graphs without a call map. The tool then says that there is none. A call map takes about 4 MB on the disk and 110 MB of memory.

If the new version reads another schema, restart later:

1. Install the program, but leave the old process running.
2. Publish graphs with the new schema. `fetch.sh` checks them with the new program and switches to them. The old process keeps its graphs in memory.
3. Restart the server.

## Go back

To an older program. It ignores the call maps, or refuses them if it only knows an older schema. Then go back to older graphs too:

```
sudo ln -sfn <version> /opt/pumpkin-call/current
sudo systemctl restart pumpkin-call.service
```

To older graphs. `pin` stops the download until you remove it, and the server follows within 30 seconds:

```
cd /var/lib/pumpkin-call
ls -t releases
sudo touch pin
sudo ln -sfn releases/<commit> current
```

## Look

- `journalctl -u pumpkin-call` lists the graphs after each change. It has no queries and no addresses.
- `journalctl -u pumpkin-call-fetch` says why graphs were refused.
