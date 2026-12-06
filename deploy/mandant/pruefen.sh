#!/bin/sh
# Prüft die Abschottung eines laufenden Mandanten-Stacks, ohne Microsoft anzusprechen.
# Aufruf im Verzeichnis des Stacks: sh pruefen.sh [Projektname, Vorgabe pz]
set -u
P=${1:-pz}
F=0
ok() { echo "OK   $1"; }
fehl() { echo "FEHL $1"; F=$((F+1)); }
ip() { docker inspect -f "{{(index .NetworkSettings.Networks \"${P}_werkzeuge\").IPAddress}}" "$P-$1-1" 2>/dev/null; }
SI=$(ip signin); WO=$(ip work); AU=$(ip ausgang)
[ -n "$SI" ] && [ -n "$WO" ] && [ -n "$AU" ] && ok "Adressen im Werkzeugnetz: signin $SI, work $WO, ausgang $AU" || fehl "Dienste fehlen"
# 1. vom Host aus kein Runner, kein IMAP
for a in "$SI:8700" "$WO:8700" "$WO:1143"; do
  if timeout 5 sh -c "exec 3<>/dev/tcp/${a%:*}/${a#*:}" 2>/dev/null || curl -s -m 5 "http://$a/health" >/dev/null 2>&1; then fehl "Host erreicht $a"; else ok "Host erreicht $a nicht"; fi
done
ip -br addr | grep -q "${AU%.*}\." && fehl "Host hat eine Adresse im Werkzeugnetz" || ok "Host hat keine Adresse im Werkzeugnetz"
# 2. Werkzeugnetz ohne direkten Ausgang, und der Ausgang lässt fremde Namen nicht durch
N="${P}_werkzeuge"
docker run --rm --network "$N" --entrypoint sh "${PZ_NGINX_IMAGE:-nginx:alpine}" -c 'timeout 5 wget -q -T 4 -O /dev/null http://1.1.1.1/ 2>/dev/null' && fehl "Werkzeugnetz erreicht das Internet direkt" || ok "Werkzeugnetz ohne direkten Weg ins Internet"
# ein ClientHello mit fremdem Namen: der Ausgang darf nichts zurückschicken und muss es protokollieren
T=$(mktemp -d); python3 "$(dirname "$0")/clienthello.py" example.com > "$T/hello"
N2=$(docker run --rm --network "$N" -v "$T:/p:ro" --entrypoint sh "${PZ_NGINX_IMAGE:-nginx:alpine}" -c "(cat /p/hello; sleep 3) | nc -w 5 $AU 443 | wc -c" 2>/dev/null)
rm -rf "$T"
[ "${N2:-x}" = "0" ] && ok "Ausgang schließt fremde Namen (example.com, 0 Byte Antwort)" || fehl "Ausgang antwortet bei example.com (${N2:-?} Byte)"
sleep 1
docker logs --since 2m "$P-ausgang-1" 2>&1 | grep -q " example.com " && ok "Ausgang protokolliert den abgewiesenen Namen" || fehl "kein Eintrag im Log des Ausgangs"
# 3. Drohne: eigener Benutzer, nur lesbares Dateisystem, kein Testbausatz, läuft
U=$(docker inspect -f '{{.Config.User}}' "$P-drohne-1"); [ "$U" = "10001:10001" ] && ok "Drohne als 10001" || fehl "Drohne als '$U'"
[ "$(docker inspect -f '{{.HostConfig.ReadonlyRootfs}}' "$P-drohne-1")" = "true" ] && ok "Drohne mit nur lesbarem Dateisystem" || fehl "Drohne schreibbar"
docker logs "$P-drohne-1" 2>&1 | grep -q TESTBAUSATZ && fehl "Testbausatz im Produkt" || ok "kein Testbausatz"
[ "$(docker inspect -f '{{.State.Running}}' "$P-drohne-1")" = "true" ] && ok "Drohne läuft" || fehl "Drohne läuft nicht"
docker logs "$P-drohne-1" 2>&1 | tail -n 3 | sed 's/^/     /'
echo "Ergebnis: $([ $F -eq 0 ] && echo 'alle bestanden' || echo "$F fehlgeschlagen")"
exit $F
