# Postgres for the local production stack: roles at first init (design 11.15) and TLS with a
# self-signed certificate generated at container start, so `sslmode=require` is exercised
# locally. Managed Postgres (RDS) replaces this image in a real deployment; roles.sql is then
# run once by an operator.
FROM postgres:17.12@sha256:97fb53376be3e4fb1a8a61421daa69dcc3bf2fa39bda3259f5245f9a455af1a9
RUN apt-get update && apt-get upgrade -y --no-install-recommends && rm -rf /var/lib/apt/lists/*
COPY roles.sql /opt/roles.sql
COPY harden.sql /opt/harden.sql
COPY 10-roles.sh /docker-entrypoint-initdb.d/10-roles.sh
COPY 20-pg-hba.sh /docker-entrypoint-initdb.d/20-pg-hba.sh
COPY entrypoint-tls.sh /usr/local/bin/entrypoint-tls.sh
RUN chmod +x /docker-entrypoint-initdb.d/10-roles.sh /docker-entrypoint-initdb.d/20-pg-hba.sh /usr/local/bin/entrypoint-tls.sh
ENTRYPOINT ["entrypoint-tls.sh"]
CMD ["postgres"]
