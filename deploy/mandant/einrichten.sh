#!/bin/sh
# Einmalig je Mandant: Geheimnisse ablegen. Aufruf: sh einrichten.sh PFAD_ZUM_TOKEN_DER_DROHNE
# Das Token der Drohne (Konto mit Profil postzugang:signer, mail:fetcher und mail-imap-proposal:depositor) wird kopiert, nicht
# ausgegeben. Das Secret der Ablage entsteht hier aus /dev/urandom und verlässt den Host nie.
set -eu
[ $# -eq 1 ] && [ -s "$1" ] || { echo "Aufruf: sh einrichten.sh PFAD_ZUM_TOKEN_DER_DROHNE"; exit 1; }
cd "$(dirname "$0")"
umask 077
mkdir -p geheim
[ -f geheim/pz_secret ] && { echo "geheim/pz_secret besteht schon; nicht überschrieben"; } || head -c 48 /dev/urandom > geheim/pz_secret
tr -d '\n' < "$1" > geheim/kern_token
chown 10001:10001 geheim/pz_secret geheim/kern_token
chmod 400 geheim/pz_secret geheim/kern_token
echo "Geheimnisse liegen in $(pwd)/geheim (Besitzer 10001, Modus 400)."
