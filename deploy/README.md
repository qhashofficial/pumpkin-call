# Running the public server

For Ubuntu 24.04 with nginx and certbot. The address stands in one place, `server_name` in `nginx.conf`.

| File | What it does |
| --- | --- |
| `pumpkin-codegraph.socket` | opens the Unix socket nginx talks to |
| `pumpkin-codegraph.service` | the server: no network, no write access, at most 4 GB and one core |
| `pumpkin-codegraph-fetch.service`, `.timer` | runs `fetch.sh` every two minutes |
| `fetch.sh` | downloads the `data` branch, checks every graph and call map, then switches to it |
| `nginx.conf` | certificate, rate limits, four addresses, no access log |

## Install

Point the name at the machine first. Then, in this directory, with the binary of the release next to these files:

```
# The program
version=$(./pumpkin-codegraph --version | cut -d ' ' -f 2)
sudo install -Dt "/opt/pumpkin-codegraph/$version" pumpkin-codegraph fetch.sh
sudo ln -sfn "$version" /opt/pumpkin-codegraph/current

# The graphs
sudo useradd --system --home-dir /nonexistent --shell /usr/sbin/nologin pumpkin-codegraph
sudo install -m 644 -t /etc/systemd/system pumpkin-codegraph*.service pumpkin-codegraph*.socket pumpkin-codegraph*.timer
sudo systemctl daemon-reload
sudo systemctl start pumpkin-codegraph-fetch.service

# The server
sudo systemctl enable --now pumpkin-codegraph.socket pumpkin-codegraph.service pumpkin-codegraph-fetch.timer
sudo curl --unix-socket /run/pumpkin-codegraph/http.sock http://localhost/status.json
```

The certificate. nginx needs one to start, so the first version of the site has only the part for Let's Encrypt:

```
name=$(sed -n 's/^ *server_name \(.*\);/\1/p' nginx.conf)
site=/etc/nginx/sites-available/pumpkin-codegraph
sudo mkdir -p /var/www/pumpkin-codegraph
sed '/ssl\|https/d' nginx.conf | sudo tee "$site" > /dev/null
sudo ln -s "$site" /etc/nginx/sites-enabled/
sudo nginx -t && sudo systemctl reload nginx
sudo certbot certonly --webroot --webroot-path /var/www/pumpkin-codegraph --cert-name pumpkin-codegraph \
  --deploy-hook 'systemctl reload nginx' -d "$name"
sudo install -m 644 nginx.conf "$site"
sudo nginx -t && sudo systemctl reload nginx
```

Check it from another machine: `scripts/verify.sh "https://$name/v1"`.

Always run `nginx -t` before a reload. A broken file stops every site on the machine at its next start.

## Update

Check the download with `gh attestation verify`. Then install the program as above, under its new version, and restart the server:

```
sudo systemctl restart pumpkin-codegraph.service
```

The socket stays open, so requests wait for the new process.

A version with the tool `calls` also serves graphs without a call map. The tool then says that there is none. A call map takes 1.6 MB on the disk and about 35 MB of memory.

If the new version reads another schema, restart later:

1. Install the program, but leave the old process running.
2. Publish graphs with the new schema. `fetch.sh` checks them with the new program and switches to them. The old process keeps its graphs in memory.
3. Restart the server.

## Go back

To an older program. It ignores the call maps:

```
sudo ln -sfn <version> /opt/pumpkin-codegraph/current
sudo systemctl restart pumpkin-codegraph.service
```

To older graphs. `pin` stops the download until you remove it, and the server follows within 30 seconds:

```
cd /var/lib/pumpkin-codegraph
ls -t releases
sudo touch pin
sudo ln -sfn releases/<commit> current
```

## Look

- `journalctl -u pumpkin-codegraph` lists the graphs after each change. It has no queries and no addresses.
- `journalctl -u pumpkin-codegraph-fetch` says why graphs were refused.
