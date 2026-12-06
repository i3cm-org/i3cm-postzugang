# Drohne Postzugang: das Programm ohne Testbausatz (cargo build --release, ohne --features testkit),
# als eigener Benutzer, ohne Shell-Werkzeuge außer denen des Basis-Images.
FROM debian:trixie-slim
COPY i3cm-postzugang /usr/local/bin/i3cm-postzugang
RUN chmod 555 /usr/local/bin/i3cm-postzugang \
 && ! grep -q TESTBAUSATZ /usr/local/bin/i3cm-postzugang \
 && mkdir -m 700 /data && chown 10001:10001 /data
USER 10001:10001
ENV PZ_STORE=/data/pz-store
STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/i3cm-postzugang"]
