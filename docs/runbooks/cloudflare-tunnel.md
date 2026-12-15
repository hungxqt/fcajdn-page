# Running behind a Cloudflare Tunnel

How the production VM is exposed without opening inbound ports: `cloudflared` runs on the VM host, the
proxy publishes only on loopback, and Cloudflare terminates public TLS. Example override without
secrets: `deploy/docker-compose.tunnel.example.yml`.

## 1. Request path

```
visitor ──HTTPS/HTTP──▶ Cloudflare edge ──tunnel──▶ cloudflared (VM host)
        ──https://localhost:443──▶ docker-proxy ──▶ proxy (nginx) ──▶ api / MinIO
```

Consequences:

- nginx never sees the visitor on port 80, so its HTTP → HTTPS redirect does not run. The edge forwards
  the visitor scheme in `CF-Visitor`; the template returns `308` to HTTPS when it says `http` (308 keeps the method and body of a POST). Also enable
  **SSL/TLS → Edge Certificates → Always Use HTTPS** for the zone.
- The TCP peer nginx sees is a Docker network gateway, not the visitor. Without `PROXY_REAL_IP_FROM`
  every visitor shares one address: one bucket for every per-IP rate limit and useless access logs.

## 2. Cloudflare settings (zone owner)

| Where | Value |
| --- | --- |
| DNS | `CNAME <host> → <tunnel-id>.cfargotunnel.com`, **Proxied**. Cloudflare refuses the CNAME while an A/AAAA record with the same name exists: replace that record, then check the route resolves to the tunnel (a stale A record pointing at an old origin showed up as 522). |
| Zero Trust → Networks → Tunnels → Public Hostname | Service **HTTPS** `localhost:443`. `HTTP` + `:443` makes nginx answer 400; `HTTP` + `:80` loops on redirects. |
| Same screen → Additional application settings → TLS | **No TLS Verify** on while the origin uses the self-signed CA. This skips origin certificate checks on the loopback hop only; to verify instead, give cloudflared the exported CA (`originCAPool`) and an Origin Server Name in the SAN, and update it whenever the CA rotates. |
| SSL/TLS → Edge Certificates | **Always Use HTTPS** on. |

The tunnel token is a credential: anyone holding it can attach a connector and receive traffic. Do not
paste it in chat. If it leaked: refresh the token in the dashboard (existing connectors keep running until
they reconnect, so also force-disconnect them from the tunnel's Connectors list), then on every host
`sudo cloudflared service uninstall && sudo cloudflared service install <new token>`.

## 3. Host and compose settings

1. Install `cloudflared` from `pkg.cloudflare.com` and `cloudflared service install <token>` (systemd).
2. Publish the proxy on loopback only: `127.0.0.1:80:80`, `127.0.0.1:443:443`, and set `PROXY_HTTPS_PORT=443`
   so the listener-80 redirect points at the published port. `ports: !override` in the example needs
   Docker Compose 2.24.4 or newer. CD reads one compose file: merge the override keys into it.
3. Trust the client IP header only from the gateways:
   ```sh
   docker network inspect <project>_edge <project>_backend \
     --format '{{.Name}} {{(index .IPAM.Config 0).Gateway}}'
   ```
   Set `PROXY_REAL_IP_FROM` to those addresses (space separated). Never a whole subnet: every container
   on it could then forge `CF-Connecting-IP`. Entries with a zero-length prefix are refused. Pin the subnets
   (example override) so the gateways do not change when the networks are recreated; pinning an existing
   network means recreating it in a maintenance window (named volumes are kept), so compare
   `docker network ls` subnets first.
4. If `STORAGE_ENDPOINT` is the public hostname, give the `proxy` service that hostname as a network
   alias on `backend`, so storage requests stay inside the host and do not depend on external DNS
   (a host resolver that cached NXDOMAIN during a DNS change broke avatars until the alias existed).
   With bundled MinIO, set `PROXY_MINIO_PATH_BUCKET` to `STORAGE_BUCKET` so `/<bucket>/` reaches MinIO.
5. Self-signed origin certificate: `PROXY_TLS_DAYS` sets the lifetime of a new pair (default 30),
   `PROXY_TLS_RENEW_BEFORE_DAYS` when `proxy-certs` replaces it (default 7). Give `proxy-certs`, `proxy`
   and `minio-proxy` the same `PROXY_TLS_SAN`, otherwise the read-only proxies try to regenerate and exit.
   CD builds the updated proxy image (when `deploy/nginx` changed), runs `proxy-certs` on every deploy, and recreates the proxies after `api`, `worker` and `scheduler` when it renews. Renewal creates a new CA,
   so after a manual run restart `proxy minio-proxy api worker scheduler`. Check the expiry:
   ```sh
   docker compose -f <compose> exec -T proxy openssl x509 -in /etc/nginx/certs/tls.crt -noout -enddate
   ```

## 4. Verification after any proxy or tunnel change

```sh
H=https://<host>
curl -sS -o /dev/null -w '%{http_code}\n' "$H/"                    # 200
curl -sS -o /dev/null -w '%{http_code}\n' "$H/api/v1/events"       # 200
curl -sS -o /dev/null -w '%{http_code}\n' "$H/_readiness"          # 403 (health stays private)
curl -sSI "http://<host>/" | grep -iE '^(HTTP|location)'           # 301/308 → https://<host>/
```

- `docker compose logs --tail=5 proxy` shows your public IP for those requests, not `172.x.0.1`.
- A request from inside the stack still reaches health endpoints:
  `docker compose exec -T proxy wget -qO- --no-check-certificate https://127.0.0.1/_readiness`.
- Storage round trip through the alias: upload and load an avatar in the UI; the scheduler logs no
  `storage_probe_failed`.
