# Postzugang für Betreiber

Dieses Dokument beschreibt den Betrieb der Drohne `i3cm-postzugang` (Fassung 0.8.1) mit ihren zwei Werkzeugen, passend zum Modul `postzugang` 0.14.1.

## Begriffe

- **Drohne:** ein eigenes Programm neben dem Kern. Es spricht über ein eigenes Konto (das Drohnenkonto) mit dem Kern.
- **Werkzeug:** ein Container, den die Drohne für eine Aufgabe nutzt. Darin läuft der i3cm-runner, ein kleiner Dienst, der Aufträge der Drohne ausführt.
- **Hülle:** das Skript, unter dem DavMail im Werkzeug läuft. Es beendet DavMail auf Anweisung der Drohne und löscht danach die Token-Datei.
- **Ablage:** die verschlüsselte Datei der Drohne mit den Token.
- **Eintrag:** der Datensatz einer Verbindung in der Ablage.
- **Stand:** die Datei je Verbindung, in der die Drohne festhält, wie weit sie Mails geholt hat.
- **Scheibe:** der Teil eines Umlaufs, in dem die Drohne Mails holt. Höchstens 30 Sekunden.

## Inbetriebnahme

1. **Netze anlegen.** Ein eigenes Netz für den Mandanten und der Weg der Drohne zum Kern (siehe [Netze](#netze)).
2. **Secret erzeugen** (siehe [Das Secret](#das-secret)).
3. **Token des Drohnenkontos ablegen.** Die Verwaltung des Mandanten legt das Drohnenkonto an und gibt Ihnen das Token. Das Konto trägt die Profile `postzugang:signer`, `mail:fetcher` und `mail-imap-proposal:depositor`, jedes ohne Raum; das letzte entfällt mit `PZ_DEPOSIT=off`. Legen Sie das Token als Datei ab, die nur die Drohne liest.
4. **Variablen setzen** (siehe [Umgebungsvariablen](#umgebungsvariablen-der-drohne)).
5. **Werkzeuge starten,** dann die Drohne. Das Programm der Drohne ist ohne Testbausatz gebaut.
6. **Startzeile prüfen.** Sie nennt die Version und den Namen des Mandanten. Sie enthält nicht „TESTBAUSATZ“.
7. **Netz prüfen.** Vom Host aus antwortet kein Runner und kein IMAP-Port.
8. **Drohne benennen.** Die Verwaltung ruft `setDrone` auf (siehe [mandant.md](mandant.md)).
9. **Probe.** Eine Person verbindet ein Postfach in einem Raum und findet die Hinweis-Mail. Die Verbindung erhält ein Postfach bei `mail` (Feld `mailbox`), und `importState` wird `läuft` oder `fertig`. Prüfen Sie an einer ungelesenen Testmail, dass sie nach dem Holen ungelesen bleibt. Danach trennt die Person wieder.

## Die vier Container je Mandant

Jeder i3cm-Mandant bekommt einen eigenen Satz aus vier Containern. Mandanten teilen sich nichts.

| Container | Inhalt | Läuft |
|---|---|---|
| Drohne | Das Programm `i3cm-postzugang`. Hält das Secret und die Ablage der Token. | dauernd |
| `signin` | DavMail im unveränderten Image, i3cm-runner als Einstieg. Anmeldung per Gerätecode. | DavMail nur während einer Anmeldung |
| `work` | DavMail im unveränderten Image, i3cm-runner als Einstieg. Holen und Ablegen mit gespeicherten Token. | DavMail, solange eine Verbindung geholt wird; sonst bei Bedarf, endet im Leerlauf |
| `ausgang` | nginx als einziger Weg der Werkzeuge nach draußen: lässt TLS nur zu `login.microsoftonline.com` und `graph.microsoft.com` durch, erkannt am Servernamen (SNI), ohne es aufzubrechen. Alles andere schließt und protokolliert er. | dauernd |

Die Drohne steuert die Werkzeuge über die HTTP-Schnittstelle des Runners (`/run`, `/health`, `/remove`, `/file`). Sie spricht DavMail über IMAP auf Port 1143 an. Den Port setzt die Drohne fest.

### Vorgaben für die Werkzeuge

- **Kein Volume für Daten.** Nur der Runner wird schreibgeschützt eingebunden. Alles andere liegt auf einem tmpfs (`/work`, 64 MiB, Modus 711).
- **Benutzer.** Der Runner läuft im Werkzeug als `root` und wechselt je Aufgabe auf eine eigene Benutzerkennung. Setzen Sie für die Werkzeuge keinen anderen Benutzer.
- **Speichergrenze.** `signin` 512 MiB, `work` 768 MiB. Die Drohne startet die JVM mit `-Xmx256m` bzw. `-Xmx512m`.
- **Verzeichnis bei Microsoft.** `signin` und `work` laufen über den gemeinsamen Endpunkt `organizations`. Microsoft findet das Verzeichnis jedes Kontos selbst; Konten aus mehreren Verzeichnissen sollen im selben `work` laufen (mit zwei Verzeichnissen noch nicht belegt).
- **Rechte.** Alle Capabilities entfernen. Der Runner braucht nur `SETUID`, `SETGID`, `CHOWN`, `FOWNER`, `DAC_OVERRIDE` und `KILL`, um je Aufgabe die Benutzerkennung zu wechseln und aufzuräumen. Dazu `no-new-privileges`.
- **Kein Zustand auf Dauer.** Die Werkzeuge halten nichts über einen Neustart hinweg. Nach einem Neustart eines Werkzeugs spielt die Drohne die Token beim nächsten Auftrag neu ein.
- **Image festlegen.** Geben Sie das DavMail-Image mit Digest an.
- **Runner-Spool** auf das tmpfs legen (`I3CM_RUNNER_SPOOL=/work/spool`).

### Vorgaben für die Drohne

- Ein Volume für die Ablage (Vorgabe `/data`). Darin liegt auch der Stand des Holens.
- Das Secret und das Token des Drohnenkontos als Dateien, nur für die Drohne lesbar.
- Genau ein Prozess je Ablage (siehe [Die Ablage](#die-ablage)).

## Netze

Der Runner nimmt jeden Auftrag ohne Anmeldung an. Wer ihn erreicht, kann im Werkzeug Befehle ausführen und die Token-Datei lesen. Der Schutz liegt allein im Netz.

- **Eigenes Netz je Mandant.** Darin liegen nur die vier Container des Mandanten. Die Drohne hängt zusätzlich in dem internen Netz, in dem sie den Kern erreicht. Die Werkzeuge hängen dort nicht.
- **Auch IMAP nur für die Drohne.** DavMail nimmt in beiden Werkzeugen IMAP-Verbindungen aus dem ganzen Netz an. Jede Verbindung hat ein eigenes Passwort, aber der Port ist offen. Niemand außer der Drohne darf ihn erreichen.
- **Kein veröffentlichter Port.** Weder Runner noch IMAP sind von außen erreichbar.
- **Der Runner darf vom Host aus nicht erreichbar sein.** Die Drohne läuft deshalb als Container im Netz des Mandanten, nicht als Prozess auf dem Host. Prüfen Sie nach dem Aufbau vom Host aus, dass kein Runner antwortet.
- **Werkzeuge ohne eingehende Verbindungen von außen, ausgehend nur zu Microsoft.** DavMail braucht die Anmelde- und Graph-Endpunkte von Microsoft über HTTPS. Die Suche nach neuen Fassungen von DavMail schaltet die Drohne ab 0.7.1 aus; vorher fragte DavMail bei jedem Start `davmail.sourceforge.net`. Alles andere sperren Sie. Im Stack unter `deploy/mandant` liegen die Werkzeuge in einem internen Netz ohne Weg nach draußen; die beiden Microsoft-Namen zeigen auf `ausgang` (`extra_hosts`), der als einziger zusätzlich in einem Netz nach draußen hängt.
- **Drohne zum Kern.** Die Drohne spricht den Kern über HTTP an. TLS ist in dieser Fassung nicht eingebaut. Führen Sie diese Strecke nur über ein internes Netz. Über sie gehen das Token des Drohnenkontos, die abzulegenden Nachrichten und alle geholten Mails.
- **Die Drohne braucht kein Internet.** Sie spricht nur mit dem Kern und den zwei Werkzeugen.

Die Drohne folgt bei Runner und Kern keinen Weiterleitungen.

## Variablen des Stacks unter `deploy/mandant`

Die Datei `.env` neben `compose.yaml` stellt den Stack eines Mandanten ein.

| Variable | Pflicht | Bedeutung |
|---|---|---|
| `PZ_PROJEKT` | nein (Vorgabe `pz`) | Name des Compose-Projekts, einer je Mandant. |
| `PZ_KERN` | ja | Adresse des Kerns aus Sicht der Drohne, z. B. `http://kern:8480`. |
| `PZ_KERN_NETZ` | ja | Vorhandenes Netz, in dem der Kern unter diesem Namen erreichbar ist. Nur die Drohne hängt darin. |
| `PZ_DAVMAIL_IMAGE` | ja | DavMail-Image mit Digest. |
| `PZ_RUNNER` | ja | Pfad des i3cm-runner auf dem Host; schreibgeschützt in beide Werkzeuge eingebunden. |
| `PZ_IMAGE` | nein | Veröffentlichtes Image der Drohne mit Digest, `ghcr.io/i3cm-org/i3cm-postzugang-drone@sha256:…`; prüfen Sie zuerst die Signatur (`deploy/mandant/README.md`). Ohne diese Angabe nimmt der Stack das selbst gebaute Image. |
| `PZ_VERSION` | nein (Vorgabe `lokal`) | Tag des selbst gebauten Images; ohne Wirkung, wenn `PZ_IMAGE` gesetzt ist. |
| `PZ_NGINX_IMAGE` | nein (Vorgabe `nginx:alpine`) | Image von `ausgang`. |
| `PZ_WERKZEUG_NETZ`, `PZ_WERKZEUG_BEREICH`, `PZ_AUSGANG_IP` | nein | Subnetz des Werkzeugnetzes, Bereich für dynamische Adressen und feste Adresse von `ausgang`. Setzen Sie sie, wenn sich die Netze mehrerer Mandanten auf einem Host nicht überschneiden dürfen. |
| `PZ_STORE_NEW` | nein | Wird an die Drohne weitergereicht, siehe unten. |
| `PZ_DEPOSIT` | nein | Wird an die Drohne weitergereicht, siehe unten. Ältere Fassungen von `compose.yaml` reichten sie nicht weiter: Prüfen Sie im Log der Drohne die Startzeile `PZ_DEPOSIT=off, no drafts are deposited`. |

Eine Variable der Drohne, die nicht in dieser Tabelle steht, erreicht sie aus `.env` nicht. Tragen Sie sie in `compose.yaml` beim Dienst `drohne` unter `environment` ein.

Das Token des Drohnenkontos und das Secret liegen als Dateien in `./geheim` (`kern_token`, `pz_secret`, Modus 400, Besitzer 10001); `einrichten.sh` legt sie an. `egress.conf` enthält die Liste der Namen, die `ausgang` durchlässt.

## Umgebungsvariablen der Drohne

Die Drohne liest ihre Einstellung beim Start aus der Umgebung. Fehlt eine Pflichtangabe, endet sie mit Code 2 und einer Meldung.

| Variable | Pflicht | Vorgabe | Bedeutung |
|---|---|---|---|
| `PZ_KERN` | ja | – | Basisadresse des Kerns, etwa `http://kern:8480`. |
| `PZ_KERN_TOKEN_FILE` | ja | – | Datei mit dem Token des Drohnenkontos. Leerraum am Rand zählt nicht. |
| `PZ_SECRET_FILE` | ja | – | Datei mit dem Secret der Drohne, mindestens 32 Byte. Der Inhalt zählt Byte für Byte. |
| `PZ_SECRET_OLD_FILE` | nein | – | Datei mit dem vorigen Secret, nur während eines Wechsels. |
| `PZ_STORE` | nein | `/data/pz-store` | Pfad der Ablage. |
| `PZ_STORE_NEW` | nein | – | `1` erlaubt, eine fehlende Ablage neu anzulegen, obwohl es schon eine gab. Nur nach bewusstem Verlust setzen, danach wieder entfernen. |
| `PZ_SIGNIN_RUNNER` | ja | – | Adresse des Runners in `signin`, etwa `http://signin:8700`. |
| `PZ_SIGNIN_IMAP` | ja | – | IMAP-Adresse von `signin`, etwa `signin:1143`. |
| `PZ_WORK_RUNNER` | ja | – | Adresse des Runners in `work`. |
| `PZ_WORK_IMAP` | ja | – | IMAP-Adresse von `work`, etwa `work:1143`. |
| `PZ_DAVMAIL` | nein | `/davmail/entrypoint.sh` | Startbefehl von DavMail im Image. Absoluter Pfad aus Buchstaben, Ziffern, `/`, `.`, `_`, `-`. Die Drohne prüft das Muster erst beim ersten Einsatz. |
| `PZ_WORKDIR` | nein | `/work/pz` | Arbeitsverzeichnis in beiden Werkzeugen, auf dem tmpfs. Gleiches Muster wie `PZ_DAVMAIL`. |
| `PZ_IDLE_MINUTES` | nein | `20` | Leerlauf in Minuten, nach dem `work` endet. `0` heißt nie. Das Holen nutzt `work` etwa alle 5 Minuten; mit einer verbundenen Verbindung tritt der Leerlauf daher nicht ein. |
| `PZ_IDLE_MAX` | nein | `240` | Obergrenze für `PZ_IDLE_MINUTES`. Größere Werte kappt die Drohne. |
| `PZ_POLL` | nein | `15` | Abstand der Umläufe in Sekunden. |
| `PZ_DEPOSIT` | nein | – | `off`: Die Drohne legt keine Entwürfe ab, sucht keine Entwurfsordner und braucht das Profil `mail-imap-proposal:depositor` nicht. Sie sagt das beim Start. Jeder andere Wert außer leer ist ein Fehler, und die Drohne startet nicht. |

Hinweise:

- Eine leere Variable `PZ_SECRET_FILE` oder `PZ_SECRET_OLD_FILE` gilt als nicht gesetzt. Eine leere Datei ist ein zu kurzes Secret; die Drohne endet mit Code 2.
- Ist die Token-Datei des Drohnenkontos unlesbar oder leer, meldet die Drohne „PZ_KERN und PZ_KERN_TOKEN_FILE fehlen“, nicht einen Dateifehler.
- Ein ungültiger Wert in `PZ_DAVMAIL` oder `PZ_WORKDIR` lässt die Drohne starten. Er zeigt sich erst später: bei der Anmeldung als `drone/pz.template`, bei der Ablage als `drone/pz.work_start`.
- Unlesbare Zahlen ersetzen die Drohne still durch die Vorgabe.
- Beim Start fragt die Drohne den Kern einmal nach dem Namen des Mandanten. Der Name steht in der Hinweis-Mail. Nach einer Umbenennung starten Sie die Drohne neu. Erreicht die Drohne den Kern beim Start nicht, bleibt der Name leer; in der Hinweis-Mail steht dann „(unbekannt)“.
- `PZ_MODE` setzen Sie nicht. Der Wert `lan` startet eine ältere Betriebsart mit einer Seite ohne Anmeldung. Sie gehört nicht in den Betrieb.
- `PZ_PLAIN_IMAP` und `PZ_CRED_…` dienen nur Testpostfächern mit Passwort. Im Betrieb bleiben sie ungesetzt.

Die Drohne meldet beim Start eine Zeile. Sie beginnt mit `i3cm-postzugang` und der Version und endet mit `Mandant <Name>`. Steht dort kein Name, erreichte die Drohne den Kern beim Start nicht. Starten Sie sie neu, bevor Personen sich anmelden.

## Das Secret

Aus dem Secret leitet die Drohne den Schlüssel ab, mit dem sie die Ablage verschlüsselt (HKDF-SHA256, dann AES-256-GCM).

### Erzeugen

Erzeugen Sie das Secret aus `/dev/urandom`, mindestens 32 Byte, je Mandant ein eigenes:

```
umask 077
head -c 48 /dev/urandom > secret
```

Die Drohne prüft nur die Länge. Ein Secret aus einem Wort oder aus gleichen Zeichen nimmt sie an, es schützt aber nichts. Verwenden Sie nur Zufall.

Die Datei darf nur die Drohne lesen. Das Secret gehört nicht in die Stack-Beschreibung, nicht in Umgebungsvariablen und nicht in ein Repository.

### Wechseln

1. Erzeugen Sie ein neues Secret.
2. Setzen Sie `PZ_SECRET_FILE` auf das neue und `PZ_SECRET_OLD_FILE` auf das alte Secret.
3. Starten Sie die Drohne neu. Sie öffnet die Ablage mit dem alten Secret und schreibt sie sofort mit dem neuen.
4. Entfernen Sie `PZ_SECRET_OLD_FILE` und löschen Sie das alte Secret. Starten Sie die Drohne neu.

Die Personen merken davon nichts. Der Schlüssel für die IMAP-Passwörter liegt in der Ablage und ändert sich beim Wechsel nicht.

Passt keines der Secrets, startet die Drohne nicht. Die Ablage überschreibt sie dabei nicht.

### Nach einem Leck

- **Nur das Secret ist abgeflossen:** Wechseln Sie es. Ohne die Ablage nützt das alte Secret nichts.
- **Secret und Ablage sind zusammen abgeflossen:** Alle Token gelten als bekannt. Halten Sie die Drohne an. Löschen Sie die Ablage. Erzeugen Sie ein neues Secret. Starten Sie mit `PZ_STORE_NEW=1`. Die Drohne setzt dann alle Verbindungen auf `abgelaufen`, und alle Personen melden sich neu an. Lassen Sie die Personen zusätzlich bei Microsoft widerrufen: Die alten Token gelten dort weiter, bis sie widerrufen sind oder verfallen.

## Die Ablage

Die Ablage ist eine Datei im Volume der Drohne. Sie ist der einzige dauerhafte Ort für Token.

### Inhalt

- Je Verbindung ein Eintrag: ID der Verbindung, Zähler der Anmeldung, Adresse, Kennung des Microsoft-Kontos, ID des Verzeichnisses, wer die Verbindung laut Kern angelegt hat, die ID des Postfachs bei `mail` und das Token.
- Je Adresse höchstens ein Eintrag. Ein neuer Eintrag ersetzt nur den derselben Verbindung. Trägt schon eine andere Verbindung die Adresse, lehnt die Drohne die Anmeldung ab und lässt den vorhandenen Eintrag unberührt.
- Das Token liegt so vor, wie DavMail es schreibt: von DavMail mit dem IMAP-Passwort der Verbindung verschlüsselt.
- Der Schlüssel für die IMAP-Passwörter. Die Drohne erzeugt ihn beim Anlegen der Ablage zufällig. Er leitet sich nicht aus dem Secret ab.

Das IMAP-Passwort einer Verbindung berechnet die Drohne aus diesem Schlüssel, der ID der Verbindung und dem Zähler der Anmeldung. Es ist nach jeder neuen Anmeldung ein anderes. Es steht in keiner Datei, in keinem Log und in keinem Auftrag an den Kern.

Die ganze Datei ist mit AES-256-GCM verschlüsselt. Wer ein Token im Klartext will, braucht also Secret und Ablage.

### Dateien

| Datei | Zweck |
|---|---|
| `<Ablage>` | Die verschlüsselte Ablage, Modus 600. |
| `<Ablage>.neu` | Zwischendatei beim Schreiben. Die Drohne schreibt, synchronisiert und benennt um. |
| `<Ablage>.lock` | Sperrdatei. Die Drohne hält darauf eine ausschließliche Sperre, solange sie läuft. |
| `<Ablage>.angelegt` | Merker: Hier gab es schon eine Ablage. |
| `<Ablage>.import/<Verbindung>.json` | Stand des Holens je Verbindung, Modus 600, unverschlüsselt. Siehe [Mails holen](#mails-holen). |

**Die Sperre.** Ein zweiter Prozess an derselben Ablage endet mit „Ablage wird von einem anderen Prozess benutzt“. Das verhindert, dass ein alter Prozess ein schon gelöschtes Token zurückschreibt. Beim Tausch des Containers muss der alte Prozess beendet sein, bevor der neue startet. Die Sperre gilt nur auf demselben Host; legen Sie die Ablage nicht auf ein Netzlaufwerk, das Dateisperren nicht sicher trägt.

**Der Merker.** Fehlt die Ablage, obwohl der Merker da ist, startet die Drohne nicht: „Ablage fehlt, obwohl sie angelegt war“. Das schützt vor einem verlorenen oder falsch eingehängten Volume. Sonst setzte der erste Abgleich alle Verbindungen auf `abgelaufen`. Prüfen Sie zuerst das Volume. Nur wenn die Ablage wirklich verloren ist, starten Sie einmal mit `PZ_STORE_NEW=1`.

Löschen Sie den Merker und die Sperrdatei nicht von Hand.

## Sicherung

- **Sichern Sie die Ablage nicht.** Nehmen Sie das Volume der Drohne von Sicherungen und Snapshots aus. Zugänge zu fremden Systemen gehören nicht in eine Sicherung.
- **Kopieren Sie Token nirgendwohin.** Nicht die Ablage, nicht die Token-Datei aus einem Werkzeug, nicht den Arbeitsspeicher eines Werkzeugs.
- **Sichern Sie Secret und Ablage nie zusammen.** Wer beide hat, hat die Token.
- **Verlust der Ablage ist kein Datenverlust.** Die Personen melden sich neu an. Mehr geht nicht verloren.
- **Verlust des Stands ist kein Datenverlust.** Die Drohne sieht dann alle Mails ab `importSince` erneut an. `mail` weist die schon geholten als Dubletten ab. Das kostet Zeit und Last, sonst nichts.

### Nach einer Wiederherstellung des Kerns

Der Abgleich bringt Kern und Ablage zusammen:

- Verbindungen, die `verbunden` zeigen, aber keinen passenden Eintrag haben, werden `abgelaufen` (Kennung `pz.no_entry`).
- Einträge, deren Verbindung im Kern einen höheren Zähler oder eine andere Adresse hat, entfernt die Drohne.
- Einträge, deren Verbindung im Kern fehlt, entfernt die Drohne erst, wenn sie zweimal im Abstand von mindestens 24 Stunden fehlt.
- Einträge, die älter als eine Stunde sind und deren Anmeldung der Kern nie bestätigt hat, entfernt die Drohne.
- Einträge, die jünger als eine Stunde sind, gelten nie als fehlend.
- Meldet der Kern gar keine Verbindungen, obwohl Einträge da sind, bricht der Abgleich ab und löscht nichts.

## Die Prüfung der Profile

Vor dem ersten Umlauf und danach jede Minute fragt die Drohne den Kern, welche Profile ihr Konto hat und ob sie pausiert ist (`GET /v1/drones/me`). Solange ein Profil fehlt, fragt sie nach 1, 2, 5 und dann alle 10 Minuten. Ein fehlendes Profil fiele sonst nicht auf: Die Drohne fände einfach nichts zu tun.

| Zeile im Log | Was sie bedeutet | Was zu tun ist |
|---|---|---|
| `all profiles are there, working` | Die Prüfung ist zum ersten Mal bestanden, oder wieder nach einem Halt. | – |
| `halted: pz.profile_missing: …` | Dem Konto fehlen die genannten Profile. Die Drohne meldet nichts an, holt nichts und legt nichts ab. Solange sie noch `postzugang:signer` hat, vergisst sie weiter die Token endender Verbindungen. | Die Verwaltung des Mandanten ordnet das Profil ohne Raum zu. Die Drohne macht ohne Neustart weiter, nach höchstens 10 Minuten. |
| `paused: …` | Die Verwaltung des Mandanten hat die Drohne pausiert (ab Kern 0.13). Sie holt nichts und legt nichts ab. Anmeldungen, neue Postfächer und das Vergessen der Token laufen weiter. | – |
| `halted: pz.auth: …` | Der Kern lehnt das Token der Drohne ab. | Neues Token ablegen und die Drohne neu starten. |
| `halted: pz.check_failed: …` | Das Konto ist kein Drohnenkonto, oder der Kern nennt dessen Profile nicht. | Konto und Version des Kerns prüfen (0.12.8 oder neuer). |
| `check of the profiles: …` | Der Kern hat nicht geantwortet. Es gilt weiter, was vorher galt. | – |

Beim Anhalten holt die Drohne die Token aus `work` zurück und hält die Werkzeuge an. Der Prozess läuft weiter, damit der Zustand im Log steht und nicht in einer Neustartschleife. Die Prüfung sieht die Namen der Profile, nicht die Räume, an denen sie zugeordnet sind.

## Was die Drohne regelmäßig tut

| Vorgang | Takt |
|---|---|
| Umlauf: Trennen, nächste Anmeldung starten, Entwurfsordner suchen, Ablagen schreiben, Postfächer bei `mail` anlegen lassen, Mails holen, Werkzeuge pflegen | alle `PZ_POLL` Sekunden |
| Mails holen | je Umlauf eine Scheibe von höchstens 30 Sekunden über alle Verbindungen |
| Postfach bei `mail` anlegen lassen nach einem Fehlschlag | stündlich je Verbindung |
| Erneuerte Token aus `work` zurückholen | alle 30 Minuten, vor jedem Anhalten, beim Start, beim Herunterfahren |
| Neue Einträge in `work` einspielen (Neustart von DavMail) | gesammelt, höchstens alle 5 Minuten. Ausnahme: Eine erfolgreiche Anmeldung spielt ihren Eintrag sofort ein und startet `work` dafür neu |
| Ablagen schreiben | höchstens ein Auftrag je Umlauf, bei der Vorgabe also 4 je Minute |
| Entwurfsordner erneut suchen nach einem Fehlschlag | nach 1, 5, 15, dann alle 60 Minuten je Postfach |
| `work` im Leerlauf beenden | nach `PZ_IDLE_MINUTES` |
| Abgleich mit dem Kern | beim Start und stündlich |

Dazu gilt:

- **Sperre des Mandanten.** Einspielen, Zurückholen, Anhalten, Ablegen und Abgleich laufen nacheinander. Die Sperre liegt in der Drohne selbst, nicht im Kern. Deshalb darf je Mandant nur eine Drohne laufen. Zwei Dinge sichern das ab: die Sperrdatei an der Ablage und das in den Einstellungen des Moduls benannte Drohnenkonto.
- **Anmeldungen laufen nacheinander.** Eine Anmeldung läuft in einem eigenen Faden und wartet bis zu 20 Minuten auf die Person.
- **Eine Anmeldung startet `work` neu.** Der neue Eintrag wird sofort eingespielt, damit die Drohne die Hinweis-Mail schreiben kann. Das unterbricht kurz Holen und Ablagen anderer Verbindungen; sie werden wiederholt. Die Anmeldung wartet dafür auf das Ende einer laufenden Scheibe.
- **Die Hinweis-Mail ist Pflicht.** Die Drohne versucht das Ablegen bis zu dreimal im Abstand von 5 Sekunden. Scheitert es bei der ersten Anmeldung, entfernt sie den Eintrag. Scheitert es bei einer erneuten Anmeldung, setzt sie den vorigen Eintrag wieder ein.
- **Prüfung vor Microsoft.** Hat eine andere Verbindung schon einen Eintrag für dieselbe Adresse, beendet die Drohne die Anmeldung, bevor DavMail startet (`target/pz.mailbox_connected`). Veraltete Einträge räumt der Abgleich ab.
- **`PZ_POLL` begrenzt den Durchsatz.** Je Umlauf nimmt die Drohne einen Ablageauftrag. Ein kürzerer Abstand erhöht den Durchsatz und die Last auf dem Kern.
- **Verwaiste Läufe.** In jedem Umlauf fragt die Drohne beide Runner. Läuft in `work` etwas, das sie nicht führt, holt sie die Token zurück und hält es an. Läuft in `signin` etwas ohne Anmeldung, hält sie es an.
- **Start.** Beim Start holt die Drohne Token aus einem noch laufenden `work` zurück, hält beide Werkzeuge an und beendet liegengebliebene Anmeldungen als `abgelaufen`.
- **Token im Skript.** Die Drohne übergibt die verschlüsselten Token im Auftrag an den Runner. Das Skript schreibt sie auf das tmpfs und ersetzt sich dann durch eine feste Schleife. In den Prozessargumenten stehen danach keine Token mehr.
- **Abgleich nur bei gesundem Kern.** Antwortet der Kern nicht oder unvollständig, bricht der Abgleich ab und löscht nichts. Er verarbeitet höchstens 20 000 Verbindungen.

## Mails holen

### Das Postfach bei `mail`

Für jeden bestätigten Eintrag ohne Postfach ruft die Drohne die Operation `makeMailbox {id}` des Moduls auf, und das Modul ruft bei `mail` `createConnectionMailbox` auf. Bei einem Modul vor 0.14.1 ruft die Drohne `mail` selbst auf.

- `mail` antwortet mit `{mailbox, created, adopted, reader}`. Die Drohne nutzt daraus nur `mailbox`, die ID des Postfachs.
- Gibt es bei `mail` ein verwaistes Postfach derselben Adresse, übernimmt `mail` es für die neue Verbindung (`adopted: true`).
- Die Drohne schreibt die ID in ihren Eintrag und meldet sie dem Modul mit `mailboxCreated`. Das Modul setzt sie einmal. Eine andere ID lehnt es mit `pz.mailbox_differs` ab; im Log steht dann „Postfach … nicht gemeldet“.
- Scheitert das Anlegen, steht der Fehler im Log („Postfach für …“). Die Drohne versucht es nach einer Stunde erneut. Ein Neustart der Drohne versucht es sofort.
- Bei einer erneuten Anmeldung bleibt das Postfach des Eintrags erhalten.

`mail` kann die Operation mit diesen Kennungen ablehnen: `mail.connection_unavailable`, `mail.connection_not_ready`, `mail.connection_mismatch`, `mail.mailbox_access`, `mail.connection_fixed`, ab `mail` 0.22.5 auch `mail.connection_unplaced`. Ihre Bedeutung steht in der Dokumentation des Moduls `mail`. Die Drohne behandelt alle gleich: Log, neuer Versuch nach einer Stunde.

`mail.connection_unplaced` heißt: Die Verbindung hat nicht genau einen eigenen Raum, jemand hat sie in einen zweiten Raum gelegt. Nehmen Sie sie aus dem Raum, in den sie nicht gehört; der nächste Versuch legt das Postfach dann an. Das Aufgabenfach, in dem eine Verbindung bei offener Aufgabe liegt, zählt nicht.

### Nur lesend

Die Drohne spricht `work` beim Holen nur mit diesen Befehlen an: `LIST`, `EXAMINE`, `UID SEARCH`, `UID FETCH` der Größen und `UID FETCH` mit `BODY.PEEK[]`.

- Kein `STORE`, kein `EXPUNGE`, kein `MOVE`, kein `COPY`, kein `SELECT`, kein `FETCH` ohne `PEEK`. Ein Test der Drohne sichert das.
- DavMail behandelt `EXAMINE` nicht als nur lesend. Allein `BODY.PEEK` schützt die Markierung „gelesen“. Prüfen Sie das bei der Inbetriebnahme an einer ungelesenen Testmail.

### Ablauf

- **Ordner.** Alle außer nicht wählbaren Ordnern, Papierkorb, Junk, Entwürfen und Postausgang samt Unterordnern. Die Drohne erkennt sie an den Special-Use-Flags und an festen Namen, deutsch und englisch.
- **Ab wann.** `UID SEARCH` mit `SINCE` aus `importSince` der Verbindung. Es zählt nur das Datum.
- **Übergabe.** Je Nachricht ein Upload an den Kern, mit einem eigenen Upload-Token, das die Drohne holt und erneuert, dann die Operation `import` von `mail` mit Postfach, Ordner, Eingangszeit, Markierungen und der Herkunft `imap`. Bis Fassung 0.6.0 gab die Drohne keine Herkunft an; die bis dahin geholten Mails behalten `import`.
- **Schlüssel.** Der Import trägt einen Idempotenzschlüssel aus Verbindung, Postfach, Ordner, UIDVALIDITY und UID. Eine Wiederholung erzeugt kein zweites Objekt.
- **Dubletten.** Weist `mail` eine Nachricht als Dublette ab, gilt sie als erledigt. Die Drohne lässt `mail` dann an der vorhandenen Mail den Ordner vermerken, in dem sie lag (`addSource`), etwa wenn die Person sie verschoben hat. Scheitert das, steht es einmal je Scheibe im Log („Fundort nicht vermerkt“); das Holen geht weiter, und die Drohne wiederholt den Vermerk nicht.
- **Große Nachrichten.** Eine Nachricht über 16 MiB geht beim Lesen in Teilen von 8 MiB an den Kern; die Drohne hält sie nie ganz im Speicher. Es gilt die Grenze des Kerns. `mail` speichert eine solche Nachricht ungeschnitten; damit Betreff, Texte und Anlagen erscheinen, muss die Schneide-Drohne von `mail` laufen.
- **Früher ausgelassene große Nachrichten.** Bis Fassung 0.3.0 ließ die Drohne Nachrichten über 16 MiB aus. Nach dem Update sucht sie diese je Ordner einmal heraus und holt sie. Dafür fragt sie die Größen aller Nachrichten seit dem gewählten Beginn ab, in den üblichen Zeitscheiben; bei einem großen Postfach sind es mehrere. Das Log nennt ihre Zahl. Nachrichten zwischen 10 und 16 MiB können dabei noch einmal gelesen werden und zählen als schon vorhanden. Andere Ordner der Verbindung warten, solange ein Ordner nachholt.
- **Abgewiesene Nachrichten.** Was `mail` oder der Kern abweist, wird gemeldet (`import/pz.import_refused`) und nach 1 Stunde, 4 Stunden, dann täglich erneut versucht. Im Log stehen Ordner, UID und Grund, kein Betreff.
- **Voraussetzung.** Geholt wird nur, wenn die Verbindung `verbunden` ist, der Zähler der Anmeldung zum Eintrag passt und das Postfach bei `mail` bekannt ist.

### Zeitscheiben

- Je Umlauf holt die Drohne höchstens 30 Sekunden, über alle Verbindungen zusammen. Die Verbindungen kommen reihum dran.
- Je Verbindung und Scheibe höchstens 50 Nachrichten oder 64 MiB.
- Nach jeder Nachricht prüft die Drohne die Frist und ein Signal zum Herunterfahren.
- Die Größen fragt sie je Stapel von 50 Nachrichten ab.
- Der Stand merkt sich den Ordner, bei dem die Scheibe endete. Die nächste fährt dort fort.
- Ist ein Durchgang nicht am Ende, geht es im nächsten Umlauf weiter (`importState = läuft`). Ist alles angesehen, ist die Verbindung nach 5 Minuten wieder dran.
- Ein großes Postfach zieht sich so über viele Umläufe. In dieser Zeit dauert jeder Umlauf bis zu 30 Sekunden länger. Anmeldungen, Trennen und Ablagen kommen dazwischen dran.

### Fehler und Wiederholungen

- **Neue Nachrichten zuerst.** Je Ordner kommen zuerst neue UIDs, dann fällige Wiederholungen. Eine dauerhaft abgewiesene Nachricht hält neue nicht auf.
- **Abgewiesene Nachricht.** Sie bleibt im Stand und wird mit wachsendem Abstand erneut versucht: nach 1 Stunde, nach 4 Stunden, danach täglich. Sie wird nie von selbst aufgegeben. Lehnt der Mailserver eine einzelne Nachricht ab (`NO`/`BAD`, kein Inhalt), gilt dasselbe. Bricht die Leitung dreimal beim Holen derselben Nachricht ab, gilt sie ebenso als abgewiesen (`imap.line`). Beantwortet der Kern den Import derselben Nachricht dreimal mit 500, stellt die Drohne sie zurück (`kernel.failed`) und macht mit der nächsten weiter. Eine solche Nachricht versucht sie einen Tag lang stündlich, danach täglich. Hat der Kern bei einem Ausfall von weniger als einem Tag alles mit 500 beantwortet, kommen die zurückgestellten Nachrichten danach binnen etwa einer Stunde. Solange eine offen ist, meldet die Drohne `importState = fehler` mit `import/pz.import_refused`. Die Kennung steht einmal im Log („abgewiesen, später erneut“). Eine Wiederholung lädt die Nachricht neu hoch, mit neuen Schlüsseln.
- **Fünf gleiche Fehler in Folge** bei neuen Nachrichten beenden den Durchgang: Die Ursache ist dann nicht die Nachricht. Die Drohne meldet `importState = fehler`. Der nächste Versuch kommt nach 60 Minuten.
- **Fehlende Rechte, ein fehlendes Postfach oder eines, das keine Mails annimmt** (`rights.denied`, `object.not_found`, `mail.not_importer`, `mail.not_a_mailbox`, `mail.cannot_freeze`, `dms.channel_retired`, `room.protected`, Antwort 401 oder 403 des Kerns) halten das Holen der Verbindung ebenso für 60 Minuten an.
- **Netz oder Kern kurz weg** (Zeitüberschreitung, Antworten 429 und 5xx, kein Platz für Uploads wie `upload.staging_full` oder `ticket.too_many`, ein pausiertes Postfach (`dms.channel_paused`), Fehler von IMAP): Die Scheibe endet, keine Nachricht wird zurückgestellt (Ausnahme: dreimal 500 auf den Import derselben Nachricht, siehe „Abgewiesene Nachricht“). Nach 5 Minuten geht es weiter. Der gemeldete Zustand ändert sich nicht, außer bei einer zurückgestellten Nachricht.
- **Ein Ordner lässt sich nicht öffnen oder durchsuchen:** Die Drohne lässt ihn in diesem Durchgang aus und schreibt eine Zeile ins Log.
- **Gelöschte Nachricht.** Eine Nachricht, die zwischen Suche und Abruf verschwindet, gilt als erledigt.

Die Drohne meldet den Zustand mit `importState` nur, wenn er sich ändert. Ein Fehler steht im Feld `importError` der Verbindung mit der Klasse `import`; `lastError` bleibt der Anmeldung vorbehalten. Mit `läuft` oder `fertig` wird `importError` geleert. Der Status der Verbindung bleibt `verbunden`.

Etwa einmal je Stunde sagt die Drohne dem Modul außerdem, dass sie da ist und welche Verbindungen sie ohne Störung holt (`alive`). Bleibt das sechs Stunden aus, findet es die Verwaltung in ihrer Fehlerliste: ein Eintrag, wenn die Drohne schweigt, sonst einer je Postfach. Eine Pause gilt als in Ordnung. `Lebenszeichen: …` im Log heißt, dass die Meldung nicht ankam; die Drohne wiederholt sie nach 5 Minuten.

### Der Stand

Je Verbindung eine Datei `<Ablage>.import/<Verbindung>.json`.

- **Inhalt:** je Ordner UIDVALIDITY, die nächste noch nicht angesehene UID und die abgewiesenen UIDs mit Zahl der Versuche, nächstem Zeitpunkt und letzter Kennung. Dazu Zähler und der Ordner der letzten Scheibe.
- **Kein Geheimnis, kein Inhalt.** Die Datei enthält Ordnernamen, aber keine Mails, keine Adressen und keine Token. Sie ist nicht verschlüsselt, Modus 600.
- **Schreiben:** nach jeder gebuchten Nachricht, über eine Zwischendatei mit Umbenennen. Schlägt das Schreiben fehl, endet die Scheibe.
- **UIDVALIDITY ändert sich:** Die Drohne sieht den Ordner von vorn an. `mail` weist die Dubletten ab.
- **Trennen:** Der Stand bleibt. Nach einer erneuten Anmeldung setzt die Drohne dort fort.
- **Entfernen:** Die Drohne löscht den Stand, sobald das Modul die Verbindung gelöscht hat.
- **Unlesbarer Stand:** Die Drohne schreibt den Fehler ins Log und versucht es nach 60 Minuten erneut. Löschen Sie die Datei, wenn sie beschädigt ist; die Drohne holt dann von vorn.

## Herunterfahren

Beenden Sie die Drohne mit `SIGTERM` (oder `SIGINT`). Eine laufende Scheibe des Holens endet nach der aktuellen Nachricht. Die Drohne beendet dann den laufenden Umlauf und danach:

1. holt die erneuerten Token aus `work` zurück;
2. hält `work` an. DavMail endet, die Hülle löscht die Token-Datei;
3. hält `signin` an;
4. schreibt „angehalten“ und endet.

Scheitert das Zurückholen, hält die Drohne trotzdem an. Dann kann die letzte Erneuerung eines Tokens verloren gehen.

Geben Sie der Drohne genug Zeit, bevor die Laufzeit sie hart beendet. Das Anhalten wartet je Werkzeug bis zu 60 Sekunden, und ein laufender Umlauf endet zuerst. Dazu kommt das Zurückholen mit bis zu drei Versuchen. Setzen Sie die Frist auf 5 Minuten.

**Reihenfolge:** Beenden Sie zuerst die Drohne, dann die Werkzeuge. Sind die Werkzeuge schon weg, kann die Drohne nichts zurückholen.

**Hartes Ende (`SIGKILL`, Absturz, Stromausfall):** Die Werkzeuge laufen weiter und halten die eingespielten Token. Starten Sie die Drohne so bald wie möglich wieder, oder beenden Sie die Werkzeug-Container von Hand. Beim Beenden eines Werkzeug-Containers verschwindet das tmpfs mit den Token.

Eine Anmeldung, die beim Herunterfahren läuft, endet im Kern nicht sofort. Sie endet als `abgelaufen`, sobald die Drohne wieder startet, sonst durch den Zeitablauf des Moduls nach bis zu 30 Minuten. Die Person startet sie neu.

## Logs

Die Drohne schreibt auf die Standard-Fehlerausgabe, je Ereignis eine Zeile mit dem Vorsatz `postzugang:`.

**Was im Log steht:**

- Start und Ende, Version, Name des Mandanten;
- IDs von Verbindungen, Anmeldungen, Postfächern und Ablagen;
- Ergebnisse als Paar aus Klasse und Kennung, etwa `target/pz.upn_differs`;
- Vorgänge am Arbeitsprozess: eingespielt, im Leerlauf beendet, unerwartet beendet, verwaist angehalten;
- das Holen je Verbindung („Holen <ID>: …“): Zahl der neuen, schon vorhandenen und übersprungenen Nachrichten, übersprungene und abgewiesene Nachrichten mit Ordnername, UID und Kennung, Gründe für ein Anhalten;
- das Anlegen des Postfachs bei `mail` mit dessen ID oder dem Fehler;
- Fehler des Abgleichs, immer mit „nichts gelöscht“;
- Fehler von Kern und Runner in gekürzter Form. Darin können die Adressen von Kern und Runner stehen.

**Was nie im Log steht:**

- Token, weder im Klartext noch verschlüsselt;
- IMAP-Passwörter, das Secret, der Schlüssel der Ablage;
- das Token des Drohnenkontos;
- Gerätecodes;
- E-Mail-Adressen von Personen;
- Inhalte und Betreffzeilen von Nachrichten.

Ordnernamen der Postfächer stehen beim Holen im Log. Sie können Namen von Personen oder Vorgängen enthalten. Behandeln Sie das Log entsprechend.

Fehlertexte des Kerns kürzt die Drohne auf eine gefilterte Kennung. Vom Runner übernimmt sie höchstens 100 Zeichen.

**Logs der Werkzeuge.** DavMail schreibt sein Log auf das tmpfs des Werkzeugs. Im Werkzeug `signin` steht darin während einer Anmeldung der Gerätecode und die Angaben von Microsoft zum angemeldeten Konto (Name, Kennungen, erteilte Rechte). Die Drohne liest daraus und prüft damit die Anmeldung. Die Hülle löscht die Logs, wenn DavMail endet. Leiten Sie die Dateien unter dem Arbeitsverzeichnis der Werkzeuge nicht in eine Log-Sammlung. Stellen Sie DavMail nicht auf ausführlichere Stufen: Dann schreibt es Anmeldedaten ins Log. Die Drohne setzt die Stufen selbst und fest.

## Fehlerkennungen

Die Drohne meldet dem Kern nur feste Paare aus Klasse und Kennung, nie freien Text.

### Anmeldung (Feld `result` der Anmeldung, `lastError` der Verbindung)

Die Werte haben die Form `{"class":…,"code":…}`. Die Anmeldung endet als `abgelehnt`, außer wo ein anderer Status vermerkt ist.

| Klasse/Kennung | Bedeutung | Was tun |
|---|---|---|
| `kernel/pz.start_refused` | Der Kern nahm den Beginn nicht an (Anmeldung nicht mehr wartend, oder die Drohne ist nicht benannt). | `setDrone` und Drohnenkonto prüfen. |
| `kernel/pz.no_owner`, `kernel/pz.no_generation` | Die Antwort des Kerns war unvollständig. | Fassung des Moduls prüfen. |
| `target/pz.bad_address` | Die Adresse folgt nicht dem unterstützten Muster. | Siehe mandant.md, nicht unterstützte Adressen. |
| `target/pz.mailbox_connected` | In der Ablage hat schon eine andere Verbindung einen Eintrag für diese Adresse. Geprüft vor dem Start von DavMail und noch einmal vor dem Schreiben des Eintrags. Der vorhandene Eintrag bleibt unberührt. | Die andere Verbindung entfernen, oder den Abgleich abwarten, wenn sie schon entfernt ist. |
| `drone/pz.template` | Ein Wert passte nicht in die Skriptvorlage. | `PZ_WORKDIR` und `PZ_DAVMAIL` prüfen. |
| `drone/pz.signin_busy` | Der Runner in `signin` wurde nicht frei. | Werkzeug `signin` prüfen, notfalls neu starten. |
| `drone/pz.signin_start` | DavMail in `signin` kam binnen 2 Minuten nicht hoch. | Image, Speicher, `PZ_DAVMAIL` prüfen. |
| `drone/pz.second_code` | Im selben Lauf erschien ein zweiter Code. Aus Vorsicht abgebrochen. | Netz des Mandanten prüfen: Niemand außer der Drohne darf IMAP in `signin` erreichen. |
| `kernel/pz.code_refused` | Der Kern nahm den Code nach mehreren Versuchen nicht an. | Kern prüfen. |
| `kernel/pz.kernel` | Der Kern war 2 Minuten am Stück nicht lesbar. | Strecke zum Kern prüfen. |
| `time/pz.code_expired` | Der Code lief ab (`abgelaufen`). | Die Person startet neu. |
| `user/pz.cancelled` | Die Person hat abgebrochen. Vom Modul gesetzt, Status `abgebrochen`. | Nichts. |
| `user/pz.disconnected`, `user/pz.removed` | Die Person hat getrennt bzw. die Verbindung wurde entfernt. Vom Modul gesetzt, Status `abgebrochen`. | Nichts. |
| `auth/pz.signin_failed` | Die Anmeldung bei Microsoft gelang nicht. Auch bei fehlendem Weg zu Microsoft. | Ausgehendes Netz von `signin` prüfen. |
| `target/pz.claims_count_N` | Im Log standen N Angaben zum Konto statt genau einer. | Bei `0`: DavMail-Fassung und Log-Einstellung prüfen. |
| `target/pz.claims_unreadable`, `pz.claims_no_name`, `pz.claims_no_tid`, `pz.claims_no_oid` | Die Angaben von Microsoft waren unlesbar oder unvollständig. | DavMail-Fassung prüfen. |
| `target/pz.personal_account` | Ein privates Microsoft-Konto. | Konto der Organisation verwenden. |
| `drone/pz.no_token_file`, `drone/pz.token_file` | Die Token-Datei fehlte oder folgte nicht dem Muster. | DavMail-Fassung prüfen. |
| `target/pz.upn_differs` | Angemeldet wurde ein anderes Konto als die Adresse der Verbindung. | Die Person meldet sich mit dem Konto des Postfachs an. |
| `target/pz.bad_tid` | Die ID des Verzeichnisses war keine gültige Kennung. | DavMail-Fassung prüfen. |
| `target/pz.scopes` | Microsoft erteilte andere Rechte als angefragt. | Zustimmung der App im Microsoft-Verzeichnis prüfen. |
| `drone/pz.store` | Die Ablage ließ sich nicht schreiben. | Volume und Platz prüfen. |
| `drone/pz.inject` | `work` ließ sich mit dem neuen Eintrag nicht starten. | Werkzeug `work` prüfen. |
| `notice/pz.notice_login`, `notice/pz.notice_failed` | Die Hinweis-Mail ließ sich nach drei Versuchen nicht schreiben. Bei der ersten Anmeldung hat die Drohne den Eintrag entfernt, bei einer erneuten den vorigen wieder eingesetzt. | Ausgehendes Netz von `work` prüfen. |
| `kernel/pz.done_refused` | Der Kern nahm den Abschluss nicht an. Gründe: Die Anmeldung war inzwischen abgelaufen oder abgebrochen (`pz.wrong_state`), oder das Modul lehnte das Konto ab (`pz.other_account`, `pz.account_mismatch`). Die Drohne sieht an der Verbindung nach und wiederholt bis zu dreimal; dann verwirft sie das neue Token. Bei einer erneuten Anmeldung gilt der vorige Eintrag weiter, sonst geht der Eintrag. Die Kennung des Moduls reicht sie nicht weiter. | Die Person startet neu. Bei `pz.other_account` hilft nur eine neue Verbindung. |
| `drone/pz.drone_restarted` | Die Drohne wurde während der Anmeldung neu gestartet (`abgelaufen`). | Die Person startet neu. |
| `drone/pz.panic` | Interner Fehler im Anmeldefaden. | Log sichern, Fehler melden. |

### Zustand der Verbindung (`lastError`, `importError`)

| Klasse/Kennung | Neuer Status | Bedeutung |
|---|---|---|
| `auth/invalid_grant` | `abgelaufen` | Microsoft lehnt das Token ab. Die Person meldet sich neu an. |
| `auth/pz.refresh_failed` | `fehler` | Das Erneuern scheiterte dreimal aus anderem Grund. |
| `drone/pz.no_entry` | `abgelaufen` | Der Kern zeigt `verbunden`, die Drohne hat keinen passenden Eintrag. |
| `import/pz.import_refused` | bleibt `verbunden` | `mail` oder der Mailserver hat mindestens eine Nachricht abgewiesen; sie wird wiederholt. `importState` ist `fehler`. |
| `import/pz.import_infra` | bleibt `verbunden` | Das Holen scheitert seit über einer Stunde an Netz, Mailserver oder Kern. Das Log nennt den Grund. |
| `import/pz.import_folder` | bleibt `verbunden` | Ein Ordner ließ sich nicht öffnen oder durchsuchen. Das Log nennt ihn. |
| `import/pz.no_import_since` | bleibt `verbunden` | Die Verbindung hat kein gültiges `importSince`; es wird nichts geholt. |
| `import/pz.mailbox_differs` | bleibt `verbunden` | Das Postfach im Kern ist ein anderes als das der Drohne. Es wird nichts geholt. |
| `import/rights.denied`, `import/object.not_found`, `import/pz.import_stopped` | bleibt `verbunden` | Dem Drohnenkonto fehlt das Recht bei `mail`, oder das Postfach fehlt. Das Holen ruht 60 Minuten. Profil `mail:fetcher` (ohne Raum) und das Postfach prüfen. |
| `import/dms.channel_retired`, `import/mail.…` | bleibt `verbunden` | Das Postfach nimmt keine Mails an. Das Holen ruht 60 Minuten; keine Nachricht wird übersprungen. |
| `import/pz.import` | bleibt `verbunden` | Ersatz für eine Kennung von `mail`, die leer oder unbrauchbar war; sonst zeigt die Drohne die Kennung von `mail` selbst. |
| `import/pz.import_same_failure` | bleibt `verbunden` | Fünf neue Nachrichten in Folge scheiterten mit derselben Kennung. Das Holen ruht 60 Minuten. Die Kennung steht im Log. |

Die Zeilen mit der Klasse `import` stehen nicht in `lastError`, sondern im Feld `importError`, zusammen mit `importState` `fehler`.

Ein Netzausfall ändert den Status nie. Dazu zählen Zeitüberschreitungen, abgelehnte oder abgebrochene Verbindungen, TLS-Fehler und die Antworten 502, 503 und 504.


### Antworten des Moduls an die Drohne

Diese Kennungen sieht nur die Drohne. An der Verbindung stehen sie nicht, im Log nur zum Teil: Die Antwort auf `signInDone` schreibt die Drohne nicht ins Log.

| Kennung | Operation | Bedeutung |
|---|---|---|
| `pz.other_account` | `signInDone` | Verzeichnis oder Konto weichen von der ersten Anmeldung der Verbindung ab. Eine Verbindung bleibt bei ihrem ersten Microsoft-Konto. |
| `pz.account_mismatch` | `signInDone` | Das gemeldete Konto ist nicht die Adresse der Verbindung. |
| `pz.wrong_state` | `signInStart`, `signInCode`, `signInDone`, `forgotten` | Anmeldung oder Verbindung stehen nicht im passenden Status. |
| `pz.mailbox_differs` | `mailboxCreated` | Die Verbindung trägt schon eine andere ID eines Postfachs. Das Modul behält die erste. |
| `pz.not_the_drone` | alle | Das Konto ist nicht das benannte Drohnenkonto. |
| `pz.bad_code_kind` | `signInCode` | Unbekannte Art des Codes; es gibt nur `ms-devicelogin`. |
| `pz.bad_user_code` | `signInCode` | Der Code hat nicht 4 bis 16 Zeichen `A-Z`, `0-9` oder `-`. |

Meldet die Drohne einen Fehler ohne Kennung, speichert das Modul `pz.unknown`.

Jeder Aufrufer kann außerdem `pz.unknown_operation` (Operation gibt es nicht) und `pz.system_only` erhalten (die Operationen `setup`, `expireSignIns`, `deleteEndedSignIns` und `checkTasks` führt nur das Modul selbst aus, bei Aktivierung, Update und nach Zeitplan).

### Ablage (Meldung an das Modul `mail`)

„Später“ heißt: Die Drohne meldet `retry`, `mail` reicht den Auftrag erneut ein. „Endgültig“ heißt `failed`: Es wurde nichts geschrieben. „Unklar“ heißt: Der Entwurf liegt vielleicht im Postfach, oder die Person hat ihn schon versandt oder verschoben. Die Drohne schreibt ihn nicht noch einmal; die Person sieht im Postfach nach und legt bei Bedarf neu ab.

Lehnt der Kern oder `mail` die Meldung selbst ab, steht im Log `Meldung: Kern 400: …`. Der Auftrag ruht dann 1, 5, 15, danach jeweils 60 Minuten, während die anderen weitergehen. Das geschieht, solange der Raum des Postfachs abgeschlossen ist (`room.protected`): Der Entwurf wird höchstens einmal geschrieben, und das Ergebnis wird nach dem Öffnen gemeldet. Ruhen 100 Aufträge oder mehr zugleich, können die anderen dahinter warten, bis es weniger sind.

Ab Fassung 0.6.0 braucht die Ablage `mail` 0.22.4 oder neuer: Vor dem Schreiben lässt die Drohne `mail` vermerken, dass sie beginnt (`beginDeposit`). Findet ein späterer Versuch diesen Vermerk, sucht die Drohne nur noch; aus jedem „endgültig“ der Tabelle wird dann „unklar“.

| Klasse/Kennung | Art | Bedeutung |
|---|---|---|
| `target/pz.connection_invalid` | endgültig | Eine der Prüfungen an der Verbindung schlug fehl. Eine Kennung für alle Fälle: nicht `verbunden`, Zähler oder Adresse passen nicht, kein Eintrag, kein bestätigendes Konto, das Ziel ist nicht das Postfach der Verbindung, oder die Drohne kennt das Postfach der Verbindung noch nicht. |
| `target/pz.confirmation_stale` | endgültig | Die Bestätigung ist älter als 7 Tage, ihr Zeitpunkt fehlt oder liegt mehr als 5 Minuten in der Zukunft. |
| `auth/pz.expired` | endgültig | Das Token gilt nicht mehr. Die Verbindung wird `abgelaufen`. |
| `auth/pz.refresh_failed` | später, beim dritten Mal endgültig | Das Erneuern scheiterte. Nächster Versuch frühestens nach 5 Minuten. |
| `pending/pz.not_yet_injected` | später | Der Eintrag ist noch nicht in `work`. Das kommt nach einem Neustart von `work` oder beim gesammelten Einspielen vor, nicht nach einer Anmeldung. Die Drohne meldet `retryAfter 60`: `mail` wartet 60 Sekunden. Die Klasse `pending` zählt bei `mail` bis zu 30 Minuten nicht als Versuch. |
| `pending/pz.work_restart`, `drone/pz.work_start` | später | `work` ließ sich nicht anhalten oder starten, oder sein Log war nicht lesbar und `work` startet neu. `pz.work_restart` kommt mit `retryAfter 60` und der Klasse `pending`. |
| `network/pz.login` | später | Anmeldung an `work` scheiterte ohne erkennbaren Grund, meist Netz. |
| `kernel/pz.kernel` | später | Die Verbindung war im Kern nicht lesbar. |
| `kernel/pz.bad_eml`, `pz.fingerprint_mismatch`, `pz.bad_deposit_id`, `pz.deposit_id_not_in_message`, `pz.bad_target`, `pz.bad_flags` | endgültig | Der Auftrag ist in sich nicht stimmig. Die Drohne schreibt nur genau die bestätigten Bytes. |
| `target/pz.no_uidvalidity`, `target/mail.folder_mismatch` | endgültig | Der Zielordner fehlt oder ist nicht mehr derselbe. |
| `server/pz.list`, `pz.examine`, `pz.search`, `pz.over_quota`, `pz.unavailable` | später | Das Postfach antwortete nicht wie erwartet oder ist voll. |
| `server/pz.too_big` | endgültig | Die Nachricht ist zu groß für das Postfach. |
| `server/pz.append_refused` | endgültig oder später | Das Postfach lehnte die Nachricht ab. Später, wenn es sie erst nach der Übergabe ablehnte: Der nächste Versuch sucht. |
| `server/pz.unverifiable` | später | Das Postfach nahm die Nachricht an, aber die Drohne findet sie noch nicht. Der nächste Versuch sucht. |
| `target/mail.folder_mismatch` nach dem Schreiben | unklar | Das Postfach nahm die Nachricht an, aber der Ordner ist nicht mehr derselbe. |
| `server/pz.begun_not_found` | unklar | Ein früherer Versuch begann und meldete kein Ergebnis, und der Entwurf liegt nicht im Ordner. |
| `kernel/pz.begin_refused` | später | `mail` vermerkte den Beginn nicht, deshalb wurde nichts geschrieben. Bleibt es dabei, ist `mail` älter als 0.22.4: Aktualisieren Sie `mail`. |
| `kernel/pz.begin_lost`, `pz.lock_too_old`, `pz.begun_elsewhere` | später | Keine Antwort von `mail`, zu wenig Zeit übrig, oder ein anderer Versuch hat begonnen. Dieser Versuch schrieb nichts. Nach `pz.begin_lost` kann der nächste Versuch als unklar enden. |
| `network/pz.append_io` | später | Die Verbindung brach beim Schreiben ab. Die Drohne meldet sich neu an und sucht: Liegt der Entwurf da, gilt er als abgelegt, sonst sucht der nächste Versuch noch einmal. |
| `config/pz.no_credentials`, `pz.bad_credential_ref`, `pz.credential_mismatch`, `pz.tls_not_built`, `network/pz.connect` | später | Das Postfach in `mail` verwendet keinen Zugang über Postzugang. Die Drohne behandelt es als Testzugang und legt nie ab. Im Betrieb nicht vorgesehen. |

Nur in der älteren Betriebsart `PZ_MODE=lan`, die nicht in den Betrieb gehört, erscheinen `config/pz.access_not_supported`, `config/pz.davmail_deposit_disabled` und `auth/pz.not_connected`.

Bei der Suche nach dem Entwurfsordner erscheinen im Log der Drohne außerdem `target/pz.drafts_folder_missing`, `pz.no_drafts_folder` und `pz.drafts_ambiguous`.

Für die Ablage gilt:

- `mail` liefert im Auftrag den Zeitpunkt der Bestätigung (`confirmedAt`), das bestätigende Konto (`confirmedBy`) und das Postfach (`mailbox`). Fehlt eines davon, lehnt die Drohne ab.
- Die Drohne prüft nicht, wer bestätigt hat. Wer bestätigen darf, entscheidet `mail` nach den Rechten des Raums.
- Das Postfach des Auftrags muss das sein, das die Drohne für die Verbindung in ihrer Ablage hält. Das gilt auch für die Suche nach dem Entwurfsordner.
- Bis die Drohne das Postfach bei `mail` hat anlegen lassen, scheitert jede Ablage über die Verbindung endgültig.

Die Klasse `pending` heißt: Die Drohne ist gleich so weit. `mail` zählt solche Meldungen bis zu 30 Minuten nicht als Versuch.

## Der Testbausatz gehört nicht ins Produkt

Das Programm kennt ein Feature `testkit`. Es dient nur dem Test ohne Microsoft und kann Einträge am Kern vorbei anlegen.

- Bauen Sie das Produkt ohne `--features testkit`. Das Feature ist nicht Vorgabe.
- Ein Programm mit Testbausatz meldet beim Start „TESTBAUSATZ, nicht für den Betrieb“. Prüfen Sie die Startzeile nach jedem Tausch des Programms.

Den Stack für den Betrieb beschreibt `deploy/mandant/README.md`.

## Bekannte offene Punkte

- **Ausgefallene Drohne, bis zu 24 Stunden.** Die Hülle im Werkzeug kennt keine Obergrenze ohne Lebenszeichen der Drohne. Fällt die Drohne aus, läuft DavMail in `work` mit den eingespielten Token weiter, bis die Drohne wieder startet oder der Auftrag des Runners nach 24 Stunden endet. Überwachen Sie die Drohne und starten Sie sie automatisch neu.
- **Verhalten des Runners am Zeitlimit.** Ob nach 24 Stunden auch DavMail sicher endet, ist nicht belegt. Das Holen nutzt `work` etwa alle 5 Minuten; der Leerlauf beendet `work` dann nicht mehr. Der Fall tritt ein, sobald 24 Stunden lang keine Anmeldung und kein Einspielen `work` neu gestartet hat.
- **Kein TLS zum Kern.** Siehe [Netze](#netze).
- **Konten aus zwei Verzeichnissen nicht erprobt.** Die Erneuerung über `organizations` ist mit Konten aus zwei Microsoft-Verzeichnissen im selben `work` noch nicht belegt.
- **„Gelesen“ bleibt unverändert: nur im Test belegt.** Dass das Holen die Markierung an einem echten Postfach nicht setzt, zeigt erst der Lauf gegen Microsoft. Siehe [Nur lesend](#nur-lesend).
- **Anmeldung bei Microsoft im Laufzeittest.** Die Schritte ohne Microsoft sind getestet, das Holen gegen einen IMAP-Nachbau. Die Anmeldung mit einem echten Konto, das Erneuern und das Zurückholen echter Token sind in dieser Fassung noch nicht im Laufzeittest belegt.
- **`UIDNEXT` wird nicht genutzt.** Die Drohne sucht in jedem Durchgang jeden Ordner ab der nächsten UID ab.
- **Abgelehntes Konto bei erneuter Anmeldung.** Lehnt das Modul den Abschluss einer erneuten Anmeldung ab, stellt die Drohne den vorigen Eintrag wieder her; der frühere Zugang bleibt. Die Hinweis-Mail der abgelehnten Anmeldung liegt schon im Postfach.
- **Speicher von `work`.** Die JVM bekommt 512 MiB Heap bei einer Grenze des Containers von 768 MiB. DavMail lädt eine Nachricht ganz, bevor es das erste Byte schickt. Sehr große Nachrichten (Exchange erlaubt bis 150 MB) sind mit DavMail noch nicht erprobt. Die Drohne wartet auf eine solche Nachricht bis zu 5 Minuten; bricht die Leitung dreimal ab, gilt die Nachricht als abgewiesen.
- **Eine große Nachricht hält den Umlauf auf.** Während sie übertragen wird, warten Anmeldungen, Ablagen und andere Verbindungen.
- **Zurückholen nur alle 30 Minuten.** Stürzt `work` zwischen zwei Rückholungen ab, kann ein erneuertes Token verloren gehen. Die Verbindung kann dann `abgelaufen` werden.
- **Trennen bei gescheitertem Zurückholen.** Kann die Drohne beim Trennen die Token nicht aus `work` zurückholen, wartet sie bis zu drei Umläufe. Danach hält sie `work` trotzdem an: Der Wunsch der Person geht vor. Das Trennen dauert dann länger, und die letzte Erneuerung der Token anderer Personen kann verloren gehen.
- **Hängender Runner.** Ein Runner, der nicht antwortet, hält jeden Umlauf 60 bis 70 Sekunden auf.
- **Log von DavMail in `work` wächst.** Es wird nicht rotiert. Ist es größer als 4 MiB, rät die Drohne nicht: Sie meldet `pending/pz.work_restart` und startet den Arbeitsprozess beim nächsten gesammelten Einspielen neu, mit frischem Log.
- **Reihenfolge der Anmeldungen.** Die Drohne nimmt eine wartende Anmeldung, nicht sicher die älteste. Nach einem Neustart beendet sie je Lauf höchstens 50 liegengebliebene Anmeldungen; den Rest beendet der Zeitablauf des Moduls.
- **Viele Meldungen bei Ausfall des Kerns.** Antwortet der Kern nicht, schreibt die Drohne in jedem Umlauf „Abgleich abgebrochen, nichts gelöscht“ ins Log.
- **`checkedAt` der Verbindung.** Das Feld zeigt den Zeitpunkt der letzten Anmeldung. Nach erfolgreicher Nutzung aktualisiert die Drohne es nicht.
- **Ältere Betriebsart im Programm.** `PZ_MODE=lan` ist noch enthalten. Nicht setzen.
- **Nicht unterstützte Adressen.** Anmeldenamen mit Apostroph, `#EXT#` oder Zeichen außerhalb von ASCII. Siehe [mandant.md](mandant.md).
