# Postzugang für die Verwaltung des Mandanten

Dieses Dokument richtet sich an Personen, die einen i3cm-Mandanten verwalten. Es beschreibt Voraussetzungen, Einrichtung, Rechte und Restrisiken.

## Begriffe

- **Drohne:** ein eigenes Programm neben dem Kern. Es spricht über ein eigenes Konto (das Drohnenkonto) mit dem Kern. Hier führt es die Anmeldungen durch, bewahrt die Token auf, holt Mails und legt Entwürfe ab.
- **Werkzeug:** ein Container, den die Drohne für eine Aufgabe startet und anhält. Hier sind es zwei mit DavMail.
- **Imperson:** das interne Konto, mit dem ein Modul seine Objekte schreibt; keine Person kann sich damit anmelden. Hier `postzugang:system`.
- **Hook:** eine Prüfung des Moduls, die der Kern vor einem Schreibvorgang aufruft und die ihn ablehnen kann.
- **Raum der Verbindung:** der Raum, den die Person bei `connect` nennt. Seine Rechte entscheiden, wer die Verbindung sieht und bedient.
- **Eigener Raum der Person:** ein Raum je Person im Modul. Darin liegen nur ihre Anmeldungen mit dem Gerätecode.
- **`move`:** der Auftrag an den Kern, ein Objekt in einen anderen Raum zu verschieben.

## Voraussetzungen

- **Kern 0.13.0-beta.5 oder neuer.**
- **Modul `tasks` 0.7 oder neuer.** Eine abgelaufene Anmeldung wird eine Aufgabe an der Verbindung.
- **Module `mail` 0.16 oder neuer und `dms` 0.6 oder neuer.** Das Modul `postzugang` verlangt `base`, `dms`, `mail` und `tasks`. Mit einem älteren `mail` verwenden Sie `postzugang` 0.6. `mail` läuft auch ohne `postzugang`.
- **Wegmodul `mail-imap-proposal`,** wenn Entwürfe abgelegt werden sollen. Es bringt das Profil und die Listen für die ablegende Drohne mit und kommt aus diesem Repository (`ways/mail-imap-proposal`). Ohne das Modul schaltet der Betreiber die Ablage ab (`PZ_DEPOSIT=off`).
- **Konten von Organisationen.** Jedes Postfach gehört zu einem Microsoft-365-Konto einer Organisation. Das Verzeichnis ist beliebig. Private Microsoft-Konten lehnt die Drohne ab.
- **Unterstützte Adressen.** Siehe [Nicht unterstützte Adressen](#nicht-unterstützte-adressen).
- **Zustimmung bei Microsoft.** Die Personen stimmen bei der Anmeldung der Anwendung DavMail zu. Je nach Einstellung des jeweiligen Microsoft-Verzeichnisses muss dessen Administration diese Zustimmung erlauben.
- **Gerätecode-Fluss erlaubt.** Microsoft empfiehlt, den Gerätecode-Fluss per Conditional Access zu sperren, und viele Verzeichnisse tun das. Ist er gesperrt, gelingt keine Anmeldung, bis die Administration des Verzeichnisses eine Ausnahme macht.
- **Eine Drohne.** Der Betreiber stellt für den Mandanten eine Drohne mit ihren zwei Werkzeugen bereit (siehe [betrieb.md](betrieb.md)).

## Einrichtung

1. **Module aktivieren.** Aktivieren Sie `mail`, dann `mail-imap-proposal`, dann `postzugang`. Beim Aktivieren legt das Modul sein Einstellungsobjekt an (`postzugang:Config`).
2. **Drohnenkonto anlegen.** Legen Sie ein Drohnenkonto an. Ordnen Sie ihm drei Profile zu, jedes **ohne Raum**:
   - `postzugang:signer`;
   - `mail:fetcher` für das Holen der Mails;
   - `mail-imap-proposal:depositor` für die Ablage von Entwürfen (entfällt mit `PZ_DEPOSIT=off`).

   Die Drohne prüft beim Start und jede Minute, ob ihr Konto diese Profile hat. Fehlt eines, arbeitet sie nicht und nennt es im Log. Es zählen nur Profile, die dem Konto selbst zugeordnet sind, nicht die einer Gruppe. Ist ein Profil stattdessen an einem einzelnen Raum zugeordnet, besteht es diese Prüfung, aber die Drohne findet nichts.

   Geben Sie das Token des Kontos nur dem Betreiber der Drohne.
3. **Drohne benennen.** Rufen Sie als Verwaltung die Operation `setDrone` mit der ID des Drohnenkontos auf: `setDrone {"account": "<ID>"}`. Nur Meldungen dieses einen Kontos zählen. Ein zweites Konto mit `signer` meldet nichts.
4. **Personen berechtigen.** Jede Person, die Postfächer verbinden soll, braucht **an dem Raum**, in dem das Postfach liegen soll:
   - `postzugang:connector`: Verbindungen in diesem Raum und darunter anlegen, lesen und bedienen;
   - `mail:reader`: die geholten Mails lesen (siehe die Dokumentation des Moduls `mail`).

   Ohne Raum zugeordnet gibt `connector` nichts. `postzugang:owner` ordnen Sie nicht zu: Das macht das Modul selbst.
5. **Raum wählen.** Legen Sie fest, in welchem Raum welches Postfach liegt. Der Raum muss im Raumbaum hängen (mit einem übergeordneten Raum). Räume, die ein Modul mitbringt, und der eigene Raum einer anderen Person werden abgelehnt (`pz.bad_room`). Wer Rechte am Raum hat, liest die Mails jedes dort verbundenen Postfachs.

Ohne benannte Drohne lehnen `connect` und `signIn` mit `pz.no_drone` ab.

### Die Einstellungen (`postzugang:Config`)

Es gibt genau ein Einstellungsobjekt je Mandant.

| Feld | Bedeutung | Wer setzt |
|---|---|---|
| `drone` | Das Drohnenkonto, dessen Meldungen zählen. | Die Verwaltung mit `setDrone`. |
| `msTenant` | Ohne Bedeutung. Das Feld bleibt lesbar, wird aber nicht mehr gesetzt und nicht mehr geprüft. | Niemand. |

Niemand schreibt das Objekt direkt. `setDrone` können Sie wiederholen, etwa nach einem Tausch des Drohnenkontos. Ab Kern 0.13.0-beta.1 lässt sich das benannte Drohnenkonto nicht löschen (`object.referenced`): Benennen Sie vorher mit `setDrone` ein anderes, oder deaktivieren Sie das Konto. Eingefrorene Einstellungen schützen es nicht.

### Die Drohne pausieren

Ab Kern 0.13 hat die Konfiguration des Drohnenkontos (`base:DroneConfig`) den Schalter `paused`. Mit `paused: true` holt die Drohne keine Mails und legt keine Entwürfe ab. Sie fragt den Schalter etwa jede Minute ab und beendet den laufenden Umlauf noch; antwortet der Kern nicht, dauert es länger. Anmeldungen, neue Postfächer und das Vergessen der Token nach einem Trennen laufen weiter. Mit `paused: false` macht sie dort weiter, wo sie aufgehört hat. Die Bestätigung eines Entwurfs gilt 7 Tage, auch während einer Pause; danach muss der Entwurf neu bestätigt werden.

Eine Pause sperrt die Drohne nicht aus: Das Konto behält seine Rechte und sein Token. Um die Drohne auszusperren, deaktivieren Sie ihr Konto.

### Update auf die Fassung 0.14.1 und Umstieg der Drohne auf 0.8.1

Aktualisieren Sie zuerst die Drohne, dann das Modul. Das Postfach einer Verbindung lässt jetzt das Modul bei `mail` anlegen. Das Profil `postzugang:signer` verliert deshalb das Recht, in jedem Raum Postfächer und Eingangskanäle anzulegen, und das Recht, Räume zu lesen. Niemand muss etwas zuordnen. Mit einer älteren Drohne bekommt eine neue Verbindung bei diesem Modul kein Postfach, im Log der Drohne steht `rights.denied`; nach dem Update der Drohne kommt das Postfach von selbst. Verbindungen mit Postfach laufen weiter wie bisher.

### Update auf die Fassung 0.14.0 und Umstieg der Drohne auf 0.8.0

Aktualisieren Sie zuerst die Drohne, dann das Modul. Neu ist **Holen pausieren** an einer Verbindung: Die Drohne holt aus diesem Postfach keine Mails mehr, die Anmeldung bleibt bestehen. Eine ältere Drohne kennt die Pause nicht und würde weiter holen, obwohl die Verbindung als pausiert angezeigt wird. Bevor Sie je auf ein älteres Modul zurückgehen, setzen Sie das Holen an allen Verbindungen fort: Es hat dafür keine Operation. Vorhandene Verbindungen laufen weiter wie bisher, niemand muss etwas tun.

Was ein Update ausgelassen hat, weil ein Raum abgeschlossen war, holt das Modul jetzt von selbst nach, innerhalb einer Stunde nach dem Öffnen.

### Umstieg der Drohne auf Fassung 0.7.3

Bis 0.7.2 konnte eine Ablage, deren Meldung abgelehnt wurde, alle anderen Ablagen des Mandanten aufhalten, etwa weil der Raum des Postfachs in diesem Moment abgeschlossen wurde. Jetzt ruht sie, und die anderen gehen weiter. Modul und Wegmodul bleiben, wie sie sind.

### Umstieg der Drohne auf Fassung 0.7.2

Ist ein Raum abgeschlossen (Kern ab 0.13.0-beta.6), rechnet die Drohne eine abgelehnte Mail nicht mehr dieser Mail an. Sie ruht 60 Minuten und macht dann dort weiter, wo sie aufgehört hat. Drohne und Modul können Sie in beliebiger Reihenfolge aktualisieren.

### Umstieg der Drohne auf Fassung 0.7.0

Die Drohne sagt `mail` jetzt, dass eine Mail über IMAP kam und in welchem weiteren Ordner sie eine schon vorhandene Mail gefunden hat. Früher geholte Mails behalten die Herkunft `import`. Sieht die Drohne eine solche Mail erneut an, etwa nach dem Verlust ihres Stands, vermerkt `mail` an ihr die Herkunft `imap`, einmal je Ordner. Aktualisieren Sie zuerst `mail` auf 0.22.5; mit einem älteren arbeitet die Drohne auch, derselbe Fundort kann dann aber doppelt vermerkt sein. Sonst ist nichts zu tun.

### Umstieg der Drohne auf Fassung 0.6.0

Aktualisieren Sie zuerst `mail` auf 0.22.4 oder neuer, dann die Drohne. Mit einem älteren `mail` legt diese Drohne keine Entwürfe ab: Jede Ablage wird wiederholt und scheitert nach mehreren Versuchen. Abruf und Anmeldungen hängen nicht davon ab. Das Modul `postzugang` und das Wegmodul bleiben, wie sie sind.

Bis 0.5.1 konnte ein Entwurf doppelt abgelegt werden: Ging die Meldung der Drohne verloren und hatte die Person den Entwurf schon versandt oder verschoben, schrieb die Drohne ihn noch einmal. Das geschieht nicht mehr. Bleibt offen, ob ein Entwurf abgelegt wurde, endet die Ablage als unklar, und die Person sieht im Postfach nach. Ein Fall bleibt: ein Entwurf, den die alte Drohne abgelegt hat und dessen Meldung beim Umstieg noch fehlt. Lassen Sie die Drohne die eingereihten Ablagen abarbeiten, bevor Sie sie aktualisieren.

### Update auf die Fassung 0.13.0

Diese Fassung braucht Kern 0.13.0-beta.5 oder neuer; ein älterer lehnt das Modul ab. Aktualisieren Sie zuerst den Kern, dann das Modul. Erst ab diesem Kern kann niemand mehr eine Verbindung über einen fremden Teil am Modul vorbei löschen.

Ab Kern 0.13.0-beta.6 lässt sich ein Raum abschließen (gegen Schreiben schützen). Bis 0.12.3 hielt ein einziger abgeschlossener Raum mit einer offenen Anmeldung alle anderen Anmeldungen des Mandanten vom Ablaufen ab, und die Prüfung auf Stillstand beim Holen konnte für alle Postfächer scheitern. Fassung 0.13.0 lässt abgeschlossene Räume aus; siehe [Abgeschlossene Räume](#abgeschlossene-räume). Gespeicherte Daten ändern sich nicht.

### Update auf die Fassung 0.12.3

Ab `tasks` 0.9 liegt eine abgelaufene Verbindung zusätzlich im Aufgabenfach der Person, die sich neu anmelden soll. Meldet sie sich an, kann die Hinweis-Mail bis Fassung 0.12.2 das Fach statt des Raums der Verbindung nennen. Fassung 0.12.3 nennt den Raum der Verbindung. Mit `tasks` 0.9 sehen die zuständige Person und die bei Abwesenheit benannte Vertretung diese Aufgabe im Fach, mit der Postfachadresse im Betreff; die Verbindung und ihre Mails zeigt das Fach ihnen nicht. Diese Fassung ändert keine Rechte und keine gespeicherten Daten; die Drohne bleibt bei 0.5.1.

### Update auf die Fassung 0.12.2

Ab Kern 0.13.0-beta.5 steht der Name eines Raums an anderer Stelle. Fassungen bis 0.12.1 finden ihn dort nicht: In der Hinweis-Mail im neu verbundenen Postfach steht „Raum: (unbekannt)“ statt des Raums, und das Formular zum Verbinden zeigt Räume mit ihrer Kennung. Rechte, Abruf und gespeicherte Daten sind nicht betroffen. Fassung 0.12.2 findet den Namen auf jedem Kern ab 0.13.0-beta.3. Von 0.12.1 aus können Sie Kern und Modul in beliebiger Reihenfolge aktualisieren. Die Drohne bleibt bei 0.5.1.

### Update auf die Fassung 0.12.1

Diese Fassung braucht Kern 0.13.0-beta.3 oder neuer; ein älterer lehnt das Modul ab. Aktualisieren Sie zuerst den Kern, dann das Modul. Die Drohne bleibt bei 0.5.1. Operationen und Typen sind die von 0.12.0.

Eine Aufgabe, die eine Verbindung oder eine Anmeldung betrifft, hält `remove` und `forceRemove` nicht mehr auf, ein Dokument aus `dms` ebenso wenig: Mit dem `tasks`, das Kern 0.13.0-beta.3 mitbringt (0.8.0-alpha.8), und mit `dms` ab 0.7.0-alpha.20 endet ein solcher Verweis, wenn die Verbindung gelöscht wird; die Aufgabe oder das Dokument bleibt.

Jeder Abschnitt des Updates endet jetzt nach etwa drei Sekunden. Bis 0.12.0 konnte es auf einem ausgelasteten Host mit vielen abgelaufenen Verbindungen an die Zeitgrenze des Kerns stoßen; das Modul blieb dann gesperrt (`module.upgrade_pending`, im Log `module.timeout`). Ist das geschehen, installieren Sie 0.12.1.

### Update auf die Fassung 0.12.0

**Haben Sie noch eine Fassung vor 0.11.0**, hängt die Reihenfolge von Ihrem Kern ab. Das Image von Kern 0.13.0 bringt `tasks` 0.8 mit.

- **Von Fassung 0.3.1 oder älter, etwa auf einem stabilen Kern 0.12** (er lehnt jede spätere Fassung ab): Aktualisieren Sie zuerst den Kern und installieren Sie danach `dms`, `tpl`, `mail` und dieses Modul in dieser Reihenfolge, jeweils in der neuesten Fassung und nach der eigenen Anleitung. Fassungen bis 0.3.1 hängen keine Aufgaben an Verbindungen, das Update von `tasks` kann also nicht daran scheitern. Bis dieses Modul aktualisiert ist, meldet keine Aufgabe eine abgelaufene Anmeldung.
- **Von einer Vorabfassung von Kern 0.13 mit Fassung 0.4.0 bis 0.10.0:** Installieren Sie zuerst 0.11.0, aktualisieren dann den Kern und installieren danach 0.12.0 oder neuer. Mit einer älteren Fassung auf dem neuen Kern kann das Update von `tasks` scheitern (siehe Fassung 0.11.0 unten). Ist das schon geschehen, installieren Sie die neueste Fassung; der nächste Modulabgleich bringt das Update von `tasks` zu Ende.

Neu in 0.12.0:

- `remove` und `forceRemove` lehnen eine Verbindung ab, auf die oder auf deren Anmeldungen noch andere Objekte mit einem schützenden Verweis zeigen (`pz.referenced`), und zwar bevor die Drohne das Token löscht. Die Meldung nennt Typ und Feld, soweit das Modul sie lesen darf (`fields`), sonst nur, dass es solche Objekte gibt (`moreHidden`); der Mandantenverwaltung listet `GET /v1/objects/{id}/blockers` sie auf. Nehmen Sie die Verbindung dort zuerst heraus. Entsteht ein solcher Verweis erst nach dem `remove`, löscht die Drohne das Token, die Verbindung steht als `getrennt` in der Fehlerliste, und ein erneuter Versuch löscht sie, sobald nichts mehr auf sie zeigt. `disconnect` geht in der Zwischenzeit.
- Eine beendete Anmeldung, auf die etwas zeigt, wird nicht nach 30 Tagen gelöscht, sondern bleibt, bis nichts mehr auf sie zeigt.
- Verbindungen, Anmeldungen, Räume und Einstellungen des Moduls lassen sich nicht klonen (`object.no_clone`).

### Update auf die Fassung 0.11.0

**Aktualisieren Sie dieses Modul vor `tasks` 0.8 oder zusammen damit.** Mit einer älteren Fassung kann `tasks` 0.8 die Aufgaben an Verbindungen nicht als offen markieren: Gibt es eine solche Aufgabe, scheitert das Update von `tasks`, und `tasks`, `dms` und `mail` bleiben mit `module.upgrade_pending` gesperrt; gibt es keine, lässt sich eine abgelaufene Anmeldung nicht mehr melden. Ist das schon geschehen, installieren Sie diese Fassung; der nächste Modulabgleich bringt das Update von `tasks` zu Ende.

Aktualisieren Sie Modul und Drohne (0.5.1), die Reihenfolge ist gleich. Beide übergehen jetzt Objekte, die vor 0.9.0 oder durch eine Schwärzung eingefroren wurden:

- Eine eingefrorene offene Anmeldung hindert die Drohne nicht mehr daran, andere Anmeldungen zu beginnen. Nach 30 Minuten verlässt ihre Verbindung den Zustand „Anmeldung“ und lässt sich anmelden, trennen oder entfernen.
- Eine eingefrorene Verbindung lässt sich weiterhin nicht anmelden, trennen oder mit `remove` entfernen. Die Verwaltung löscht sie jetzt mit `forceRemove`, ohne die Frist von 7 Tagen; ihre Adresse ist dann wieder frei. Die Drohne löscht das Token frühestens 24 Stunden, nachdem sie das Fehlen der Verbindung bemerkt hat. Lassen Sie den Zugriff deshalb bei Microsoft widerrufen. Wurde die Verbindung eingefroren, während sie getrennt oder entfernt wurde, löscht die Drohne das Token sofort, kann es aber nicht melden: Die Verbindung steht dann bis zum `forceRemove` in der Fehlerliste.
- Bei eingefrorenen Einstellungen arbeitet die Drohne weiter. Ein Stillstand wird aber nicht gemeldet, und `setDrone` kann keine andere Drohne benennen.

### Update auf die Fassung 0.10.0

Diese Fassung braucht Kern 0.13.0-alpha.2 oder neuer; die Drohne bleibt bei 0.5.0. Aktualisieren Sie zuerst den Kern: Ein älterer lehnt das Modul ab, denn dort bliebe die Adresse einer entfernten Verbindung belegt. Eine entfernte Verbindung behält ihre Adresse jetzt im gelöschten Objekt und in dessen Verlauf; bisher wurde sie im gelöschten Objekt überschrieben und stand nur noch im Verlauf. Das Postfach lässt sich wie bisher neu verbinden.

### Update auf die Fassung 0.9.0

Aktualisieren Sie das Modul; die Drohne bleibt bei 0.5.0. Der Kern lehnt es ab jetzt ab, eine Verbindung, eine Anmeldung, den Eintrag zum eigenen Raum einer Person (`postzugang:Space`) oder die Einstellungen einzufrieren (`object.no_freeze`). Was schon eingefroren ist, bleibt es, und Einfrieren lässt sich nicht zurücknehmen: Eine eingefrorene Verbindung lässt sich nicht mehr anmelden, trennen oder entfernen, die Drohne behält ihr Token, und ihre Adresse bleibt belegt; bei eingefrorenen Einstellungen wird ein Stillstand womöglich nicht gemeldet. Eine eingefrorene offene Anmeldung hält das Ablaufen der übrigen nicht mehr auf; sie bleibt aber offen, ihre Verbindung bleibt in der Anmeldung stehen, und sie kann die Drohne daran hindern, andere Anmeldungen zu beginnen. Der Betreiber kann ein solches Objekt mit einer Schwärzung weiterhin einfrieren, aber nur mit `--freeze-structure`.

### Update auf die Fassung 0.8.0

Aktualisieren Sie das Modul; die Drohne bleibt bei 0.5.0. Verbindungen, Anmeldungen und die eigenen Räume der Personen nennen ihre Person ab jetzt nur noch mit der Kennung des Kontos. Das Update stellt den Bestand um, außer eingefrorenen Objekten. Das bereitet auf eine kommende Fassung des Kerns vor, in der ein Verweis sein Ziel vor dem Löschen schützt: Das Konto einer Person lässt sich auch dort löschen. Eine Aufgabe „neu anmelden“ oder „Zugriff entziehen“, die der Person zugewiesen ist, nennt das Konto weiterhin; deaktivieren Sie das Konto zuerst, dann gibt die stündliche Prüfung die Aufgabe an `processOwner`, höchstens 20 Aufgaben je Lauf. Von Hand neu zuweisen müssen Sie eine Aufgabe, die zu einem Aufgabenbaum oder einer Serie gehört, eine, die von Hand weitere Zuständige bekommen hat, und eine geschlossene Aufgabe „Zugriff entziehen“.

Das Update schreibt jede Verbindung einmal, außer eingefrorenen. Bricht es mit `lock.held` oder `order.retry` ab, weil in dem Moment etwas anderes eine Verbindung oder das Konto einer Person geschrieben hat, bleibt das Modul mit `module.upgrade_pending` gesperrt; der Betreiber wiederholt den Modulabgleich, dabei geht nichts verloren und nichts geschieht doppelt. Hat ein früheres Update (0.4.0 bis 0.7.0) das Modul wegen einer eingefrorenen Verbindung so zurückgelassen, kommt es mit dieser Fassung durch.

Frieren Sie Verbindungen, Anmeldungen, die eigenen Räume der Personen und die Einstellungen dieses Moduls nicht ein; ab 0.9.0 lehnt der Kern es ab.

Eine Verbindung bleibt bestehen, wenn das Konto ihrer Person gelöscht wird: Sie holt weiter, und wenn eine neue Anmeldung nötig ist, geht die Aufgabe an `processOwner`.

### Update auf die Fassung 0.7.0

Sie bringt das Recht an Kanälen (`dms:Channel`) mit, nach dem `mail` ab 0.15 bei der Drohne fragt. Aktualisieren Sie zuerst `dms` und `mail`, dann dieses Modul: Der Kern lehnt es ab, solange `dms` den Typ nicht kennt. Zwischen den beiden Updates erhalten neue Verbindungen kein Postfach; die Drohne versucht es von selbst erneut. Bestehende Postfächer laufen weiter. Die Drohne bleibt bei 0.5.0.

### Update auf die Fassung 0.6.0

Aktualisieren Sie Modul und Drohne (0.5.0) zusammen. Eine ältere Drohne gibt kein Lebenszeichen und stünde nach sechs Stunden als stumm in der Fehlerliste. Die Überwachung beginnt mit dem Update.

### Update auf die Fassung 0.5.0

Aktualisieren Sie Modul und Drohne (0.4.0) zusammen: Drohne anhalten, Modul aktualisieren, neue Drohne starten. Eine ältere Drohne findet die zu löschenden Token nicht, und die neue braucht diese Fassung des Moduls. Verbindungen, die gerade getrennt oder entfernt wurden, laufen von selbst weiter. Kommt die Drohne verspätet, erhalten die betroffenen Personen nach einem Tag die Aufgabe, den Zugriff zu widerrufen.

### Update auf die Fassung 0.4.0

1. Zuerst den Kern auf 0.13.0-alpha.2 oder neuer und `tasks` auf 0.7 bringen. Ein älterer Kern lehnt das Modul ab. Die Fassung von `tasks` prüft er nicht: Mit einer älteren kann die Drohne eine abgelaufene Anmeldung nicht melden, und das Update scheitert, wenn schon eine Verbindung abgelaufen ist.
2. Das Modul aktualisieren. Schon abgelaufene Verbindungen bekommen ihre Aufgabe beim Update.
3. `processOwner` denen zuweisen, die sich um Verbindungen ohne aktive Person kümmern. Hat niemand das Profil, sieht über diese Rolle niemand diese Aufgaben.

Die Drohne bleibt, wie sie ist.

### Update auf die Fassung 0.3.0

Profile tragen keine Bedingungen mehr. Rechte wirken am Raum der Zuordnung. Gehen Sie diese Schritte gemeinsam mit dem Betreiber, in dieser Reihenfolge. Wird zugleich der Kern von einer Version vor 0.12 aktualisiert, lädt er die alte Fassung des Moduls nicht (`module.conditions_unsupported`); es geht nichts verloren, und nach Schritt 3 arbeitet das Modul wieder. Installieren Sie `mail` 0.14 vor den beiden Modulen aus diesem Repository, sonst lehnt der Kern sie ab (`profile.unknown_type`).

1. Drohne anhalten.
2. `mail-imap-proposal` aktivieren, außer wenn keine Entwürfe abgelegt werden sollen.
3. Modul aktualisieren. Es geht den Bestand in Abschnitten durch und ordnet `owner` jeder Person zu, die im Modul schon einen eigenen Raum hat. Verbindungen, Postfächer und Token bleiben, wie sie sind; niemand meldet sich neu an.
4. Dem Drohnenkonto `mail:fetcher` und `mail-imap-proposal:depositor` ohne Raum zuordnen und seine Zuordnungen von `mail:importer` und `mail:depositor` beenden.
5. `connector` allen, die es bisher ohne Raum hatten, an einem Raum zuordnen. **Bis dahin können diese Personen weder Postfächer verbinden noch sich neu anmelden.**
6. Von Hand angelegte Zuordnungen von `postzugang:owner` ohne Raum beenden. Sie geben nichts mehr.
7. Den Betreiber die Drohne in der Fassung 0.3.0 oder neuer starten lassen. Die Drohne 0.1.0 arbeitet nicht mit dieser Fassung.

Von der Fassung 0.1.0 des Moduls gilt außerdem:

- Verbindungen bleiben im eigenen Raum der Person. Die Person liest sie dort weiter.
- `importSince` wird der Zeitpunkt des Updates. Die Drohne holt also nur Mails ab dem Update.

## Rechte und Profile

| Profil | Für wen | Was es erlaubt |
|---|---|---|
| `postzugang:connector` | Personen, an einem Raum | `create`, `read` und `write` an Verbindungen, `read` an Räumen, am Raum der Zuordnung und darunter. Wer es hat, legt dort Verbindungen an, liest sie und bedient sie über die Operationen. Trennen und Entfernen darf, wer eine Verbindung angelegt hat, auch ohne dieses Profil. |
| `postzugang:owner` | Personen, vom Modul zugeordnet | Liest, was im eigenen Raum der Person im Modul liegt: ihre Anmeldungen und Verbindungen aus der Fassung 0.1.0. Das Modul ordnet es an diesem Raum zu, beim ersten `connect` oder `signIn`. |
| `postzugang:admin` | Verwaltung | Liest alle Verbindungen in allen Räumen, alle Anmeldungen und die Einstellungen. Darf `setDrone`, `remove` und `forceRemove` aufrufen. Sieht in der Fehlerliste Token, die die Drohne nicht löschen konnte, und Postfächer, die nicht mehr geholt werden, und darf es erneut versuchen lassen. Wer den Mandanten verwaltet (`base:admin`), zählt ebenfalls. |
| `postzugang:processOwner` | Wer sich um Verbindungen kümmert, deren Person kein aktives Konto mehr hat | Liest alle Verbindungen und **alle Aufgaben des Mandanten, auch die anderer Module und die, die Personen für sich selbst angelegt haben**. Sparsam zuweisen. Die Aufgabe „neu anmelden“ einer solchen Verbindung geht an diese Rolle. Wer sie hat, sieht, was offen ist; für die neue Anmeldung braucht es auch `connector` am Raum und das Passwort des Postfachs. |
| `postzugang:signer` | Das Drohnenkonto, ohne Raum | Liest alle Verbindungen, Anmeldungen und Einstellungen. Meldet über Operationen. An zu löschenden Token darf es auch schreiben, um sie zu sperren und Fehlversuche zu melden. Liest keine Räume und keine Konten und legt nichts an. |
| `postzugang:keeper` | Die Imperson des Moduls (`postzugang:system`) | Schreibt alle Objekte des Moduls, Verbindungen in jedem Raum. Kein Mensch und keine Drohne erhält dieses Profil. |
| `postzugang:granter` | Die Imperson `postzugang:assigner` | Ordnet einer Person `owner` an ihrem eigenen Raum zu, sonst nichts. Kein Mensch und keine Drohne erhält dieses Profil. |

Grundsätze:

- **Geschrieben wird nur über Operationen.** Ein Hook lehnt jedes direkte Anlegen, Ändern, Löschen, Verknüpfen und Lösen an den Objekten des Moduls ab. Das gilt für jede Identität außer der Imperson des Moduls, auch für die Verwaltung und für Personen mit `connector`. Die Kennung ist `pz.write_via_operations`. Ausgenommen ist die Aufgabe an einer Verbindung: Wer dort Aufgaben schreiben darf, ändert Status, Notizen, Termine und Zuständige. Hängen Sie keine Unteraufgaben darunter: Eine ohne eigenen Raum blockiert neues Anmelden, Trennen und Entfernen, bis sie gelöscht ist.
- **Das Recht am Raum entscheidet.** `connect` fragt den Kern, ob die aufrufende Person im genannten Raum Verbindungen anlegen darf (`create`). `signIn`, `disconnect` und `remove` fragen, ob sie die Verbindung schreiben darf (`write`). `disconnect` und `remove` stehen außerdem immer der Person offen, die die Verbindung angelegt hat. Das Schreibrecht markiert nur, wer bedienen darf. Direkt schreiben lässt der Hook trotzdem nicht.
- **Anmeldungen bleiben privat.** Die Anmeldung mit dem Gerätecode liegt im eigenen Raum der Person, die sie gestartet hat. `connect` und `signIn` legen diesen Raum beim ersten Aufruf an und geben der Person dort `owner`. Andere Leser des Raums der Verbindung sehen den Code nicht.
- **Das Feld `ownerId` der Verbindung** nennt, wer sie angelegt hat. Rechte folgen daraus nicht.
- **Das Profil `admin` trägt ein Schreibrecht an den Einstellungen.** Es markiert nur, wer verwaltet.

### Rechte je Raum

- Sie ordnen `connector` und `mail:reader` an einem Raum zu. Sie wirken dort und in den Räumen darunter.
- Das Postfach bei `mail` liegt unter dem Raum der Verbindung. Es gelten die Rechte des Raums.
- Am obersten Raum mit dessen ID zugeordnet, gilt `connector` im ganzen Mandanten. Tun Sie das nur bei Personen, denen Sie alle verbundenen Postfächer anvertrauen.

### Wer ruft welche Operation auf

| Operation | Aufrufer | Wirkung |
|---|---|---|
| `connect {room, address, importSince, label?}` | Wer im Raum Verbindungen anlegen darf | Legt die Verbindung im Raum an und startet eine Anmeldung. Höchstens 5 Anmeldungen je Person und Stunde. |
| `signIn {id}` | Wer die Verbindung schreiben darf | Startet eine neue Anmeldung für eine vorhandene Verbindung. |
| `cancelSignIn {id}` | Die Person, die die Anmeldung gestartet hat | Bricht die Anmeldung ab. |
| `pauseFetching {id}` | Wer die Verbindung schreiben darf oder sie angelegt hat, oder die Verwaltung | Die Drohne holt aus diesem Postfach keine Mails mehr. Anmeldung und Ablagen bleiben. |
| `resumeFetching {id}` | Wer die Verbindung schreiben darf | Die Drohne macht dort weiter, wo sie aufgehört hat, ohne neue Anmeldung. |
| `disconnect {id}` | Wer die Verbindung schreiben darf oder sie angelegt hat | Die Verbindung wird sofort `getrennt`. Die Drohne löscht das Token. |
| `remove {id}` | Wer die Verbindung schreiben darf oder sie angelegt hat, oder die Verwaltung | Die Drohne löscht das Token. Danach löscht das Modul die Verbindung. Die Verwaltung darf das in jedem Zustand. |
| `forceRemove {id}` | Nur die Verwaltung | Löscht eine Verbindung, deren Token die Drohne seit mindestens 7 Tagen nicht gelöscht hat, für den Fall, dass die Drohne nicht mehr antwortet; oder eine eingefrorene Verbindung, sofort. |
| `setDrone {account}` | Nur die Verwaltung | Benennt das Drohnenkonto. |

Alle diese Operationen gelten nur für Personenkonten, nicht für Drohnen- oder Agentenkonten. Andere Konten erhalten `pz.person_required`.

Die Drohne meldet über eigene Operationen: `signInStart`, `signInCode`, `signInDone`, `signInFailed`, `connectionState`, `forgotten`, `makeMailbox`, `mailboxCreated`, `importState` und `alive`. Nur das benannte Drohnenkonto darf sie aufrufen.

**Kann die Drohne ein Token nicht löschen,** versucht sie es etwa 14 Stunden lang. Danach steht die Verbindung in der Fehlerliste unter „forget“, mit dem Schritt, der scheiterte. Lassen Sie die Drohne vom Betrieb reparieren und wählen Sie dann „Erneut versuchen“. „Verwerfen“ wird abgelehnt (`pz.token_not_dropped`), denn das Token bliebe unbemerkt in der Drohne. Das Profil `postzugang:admin` sieht die Liste und darf erneut versuchen. Unabhängig davon erhält die Person, die das Postfach verbunden hat, nach 24 Stunden die Aufgabe, den Zugriff bei Microsoft zu widerrufen.

**Steht das Holen** sechs Stunden still, steht es in der Fehlerliste unter „fetch“. Ein Eintrag an den Einstellungen des Moduls heißt, dass die Drohne insgesamt schweigt: Lassen Sie den Betrieb nachsehen. Ein Eintrag an einer Verbindung heißt, dass nur dieses Postfach nicht geholt wird; das Log nennt den Fehler. Wählen Sie nach der Reparatur „Erneut versuchen“; von selbst verschwindet der Eintrag nicht. Steht das Holen immer noch, ist er binnen einer halben Stunde wieder da. „Verwerfen“ wird abgelehnt (`pz.still_watched`). Ein Postfach, das niemand mehr braucht, trennen Sie; dann räumt „Erneut versuchen“ den Eintrag ab. Eine pausierte Drohne wird nicht gemeldet, solange sie läuft; eine abgeschaltete schon. Eine Verbindung, deren Holen pausiert ist, wird nicht gemeldet.

Nach `forceRemove` kann das Token noch in der Ablage der Drohne liegen. Die Drohne entfernt den Eintrag beim Abgleich, frühestens 24 Stunden nachdem sie das Fehlen zum ersten Mal bemerkt hat. Lassen Sie in diesem Fall bei Microsoft widerrufen. Dasselbe gilt nach jedem `remove`: Die Verbindung ist danach gelöscht, und i3cm erinnert nicht mehr an den Widerruf.

### Ein Postfach höchstens einmal je Mandant

Die Adresse einer Verbindung ist im Mandanten eindeutig und unveränderlich.

- Ein zweites `connect` mit derselben Adresse endet mit `pz.mailbox_connected`, gleich in welchem Raum. Die Meldung nennt weder den Raum noch die ID der anderen Verbindung.
- Das gilt in jedem Zustand der Verbindung, bis sie entfernt ist.
- **Ausnahme:** Eine Verbindung, die nie verbunden war und deren Anmeldung beendet ist, hält die Adresse nicht. Das nächste `connect` mit derselben Adresse löscht sie im selben Auftrag, gleich wer es aufruft. Eine vertippte oder fremde Adresse bleibt so nicht belegt.
- `connect` verrät damit, ob eine Adresse im Mandanten verbunden ist. Das ist angenommen.
- Eine Verbindung bleibt beim Microsoft-Konto ihrer ersten Anmeldung. Meldet eine spätere Anmeldung ein anderes Verzeichnis oder ein anderes Konto unter derselben Adresse, lehnt das Modul mit `pz.other_account` ab.
- Wer ein Postfach mit anderen teilen will, gibt ihnen Rechte am Raum.

### Das Postfach bei `mail`

- Nach der ersten erfolgreichen Anmeldung bittet die Drohne das Modul um ein Postfach, und das Modul ruft bei `mail` die Operation `createConnectionMailbox` auf. `mail` legt ein Postfach (`mail:Mailbox`) für die Verbindung an.
- Die Drohne merkt sich die ID in ihrer Ablage und meldet sie mit `mailboxCreated`. Sie steht danach im Feld `mailbox` der Verbindung.
- Die ID wird einmal gesetzt. Eine andere ID lehnt das Modul später mit `pz.mailbox_differs` ab.
- Die Drohne holt nur in dieses Postfach und legt Entwürfe nur dorthin ab.
- Gibt es bei `mail` schon ein verwaistes Postfach derselben Adresse, etwa nach dem Entfernen einer früheren Verbindung, übernimmt `mail` es für die neue Verbindung. Die früher geholten Mails bleiben dann im selben Postfach.
- Scheitert das Anlegen, versucht die Drohne es stündlich erneut. Bis dahin holt sie nichts, und Ablagen scheitern.

### Was das Modul selbst prüft

- **Zeitablauf.** Alle 5 Minuten beendet das Modul Anmeldungen, deren Code seit mehr als 5 Minuten abgelaufen ist. Ebenso Anmeldungen, die länger als 30 Minuten ohne Code warten.
- **Aufräumen.** Jede Stunde löscht das Modul beendete Anmeldungen, 30 Tage nachdem sie angefordert wurden. Verbindungen bleiben.

Eine Kontoprüfung gibt es nicht mehr. **Beim Ausscheiden einer Person geschieht nichts von selbst:**

- Die Verbindungen, die sie angelegt hat, bleiben verbunden. Sie gehören zum Raum.
- Entziehen Sie der Person die Rechte am Raum und deaktivieren Sie ihr Konto.
- Soll auch das Postfach nicht mehr verbunden sein, entfernen Sie die Verbindung mit `remove` und lassen Sie bei Microsoft widerrufen.

### Abgeschlossene Räume

Ab Kern 0.13.0-beta.6 lässt sich ein Raum abschließen: Niemand schreibt mehr darin, auch das Modul nicht. Für eine Verbindung in einem abgeschlossenen Raum heißt das:

- **Pausieren Sie vorher das Holen** an den Verbindungen im Raum (`pauseFetching`) und setzen Sie es nach dem Öffnen fort (`resumeFetching`). Dann holt die Drohne dort nichts, es entsteht kein Eintrag in der Fehlerliste, und nach dem Fortsetzen holt sie nach ein bis zwei Minuten weiter. Fortsetzen kann nur, wer die Verbindung schreiben darf (`connector` am Raum); die Verwaltung ohne dieses Recht kann nur pausieren. Die folgenden Punkte zum Holen gelten für Verbindungen, die nicht pausiert sind.
- **Nichts Neues.** Dort wird kein Postfach verbunden, niemand meldet sich neu an, und die Drohne holt keine Mails. Es geht keine Mail verloren: Nach dem Öffnen macht die Drohne dort weiter, wo sie aufgehört hat, spätestens nach 60 Minuten.
- **Eine Ablage,** die schon eingereiht ist, wartet, bis der Raum offen ist. Wurde der Entwurf kurz vorher geschrieben, liegt er einmal im Postfach, und `mail` erfährt es spätestens 60 Minuten nach dem Öffnen.
- **Eine offene Anmeldung** bleibt, wie sie ist, und endet nach dem Öffnen.
- **`disconnect` und `remove` werden abgelehnt** mit `room.protected` oder `pz.not_allowed`, und die Drohne behält das Token. Trennen Sie Postfächer, die niemand mehr braucht, bevor Sie den Raum abschließen. Soll der Zugriff enden, ohne den Raum zu öffnen, entziehen Sie ihn bei Microsoft.
- **Ausnahme nur mit Kern 0.13.0-beta.6: eine Verbindung mit offener Aufgabe.** Sie liegt auch im Aufgabenfach der Person, die sich neu anmelden soll. Dieses Fach ist nicht abgeschlossen, deshalb kann das Modul die Verbindung weiter schreiben, und die Person, die das Postfach verbunden hat, kann es trennen und entfernen. Verlassen Sie sich nicht darauf: Ab Kern 0.13.0-beta.7 ist eine solche Verbindung abgeschlossen wie jede andere.
- **Nach dem Öffnen** kann in der Fehlerliste einmal stehen, dass sechs Stunden lang keine Mail geholt wurde, wenn der Raum länger abgeschlossen war. Wählen Sie „Erneut versuchen“; läuft das Holen wieder, bleibt der Eintrag weg.
- **Schließen Sie den Raum `postzugang` des Moduls nicht ab,** auch keinen darüber. Sonst kann sich niemand anmelden, offene Anmeldungen laufen nicht ab, und eine ausgefallene Drohne wird nicht gemeldet.

### Meldungen bei Einrichtung und Verwaltung

| Kennung | Bedeutung | Was tun |
|---|---|---|
| `pz.admin_required` | `setDrone` ohne Verwaltungsrecht. | Als Verwaltung aufrufen. |
| `pz.not_a_drone` | Das bei `setDrone` genannte Konto ist kein Drohnenkonto. | Die ID eines Drohnenkontos angeben. |
| `pz.no_drone` | Keine Drohne benannt. | `setDrone` aufrufen. |
| `pz.not_the_drone` | Ein anderes Konto als das benannte Drohnenkonto meldet. | `setDrone` und das Token der Drohne prüfen. |
| `pz.not_set_up` | Die Einstellungen oder der Raum des Moduls fehlen. | Modul deaktivieren und wieder aktivieren, oder den Betreiber fragen. |
| `pz.not_allowed` | `connect`, `signIn`, `disconnect` oder `remove` ohne das Recht, im Raum Verbindungen anzulegen oder zu ändern, oder der Raum ist abgeschlossen. | `connector` zuordnen oder den Raum öffnen. |
| `room.protected` | Der Raum der Verbindung ist abgeschlossen (gegen Schreiben geschützt). | Den Raum öffnen, dann noch einmal versuchen. |
| `pz.mailbox_connected` | Die Adresse ist im Mandanten schon verbunden. | Rechte am Raum der vorhandenen Verbindung vergeben, oder diese entfernen. |
| `pz.token_not_dropped` | „Verwerfen“ in der Fehlerliste, obwohl das Token noch nicht gelöscht ist. | Drohne reparieren und erneut versuchen. Nach 7 Tagen geht `forceRemove`. |
| `pz.still_watched` | „Verwerfen“ in der Fehlerliste bei stehendem Holen. | Ursache beheben und erneut versuchen. Ein Postfach, das niemand braucht, trennen. |
| `pz.not_stuck` | `forceRemove` vor Ablauf der 7 Tage, oder es wartet kein Token auf das Löschen, und die Verbindung ist nicht eingefroren. | `remove` verwenden. Die Drohne bestätigt binnen Minuten. |
| `pz.not_found` | Das Objekt gibt es nicht, oder der Aufrufer darf es nicht bedienen. Beide Fälle haben absichtlich dieselbe Antwort. | ID und Rechte prüfen. |
| `pz.person_required` | Der Aufrufer ist kein Personenkonto, oder das Konto ist deaktiviert. | Als Person aufrufen. |
| `pz.broken_space` | Der eigene Raum einer Person im Modul fehlt. | Prüfen, ob Objekte des Moduls verschoben wurden. Sonst den Betreiber fragen. |
| `pz.bad_params` | Ein Parameter fehlt oder ist falsch. | Aufruf prüfen. |
| `pz.bad_address` | Die Adresse folgt nicht dem unterstützten Muster. | Siehe [Nicht unterstützte Adressen](#nicht-unterstützte-adressen). |
| `pz.write_via_operations` | Jemand wollte ein Objekt des Moduls direkt schreiben. | Die Operationen verwenden. |

## Was die Verwaltung sieht und was nicht

**Sie sehen** (Profil `admin`):

- alle Verbindungen in allen Räumen: Adresse, Bezeichnung, Status, Zeitpunkte, das Microsoft-Verzeichnis, die Kennung und den Namen des angemeldeten Microsoft-Kontos, wer angelegt hat, die ID des Postfachs bei `mail`, den Zustand des Holens, die letzte Fehlerkennung;
- alle Anmeldungen mit Status und Ergebnis. Während eine Anmeldung auf die Eingabe wartet, auch den Gerätecode. Nach dem Ende löscht das Modul den Code;
- die Einstellungen.

Die Sicht `connections` zeigt jeder Person die Verbindungen, die sie lesen darf. Mit dem Profil `admin` sehen Sie dort alle Verbindungen des Mandanten. Mit `connector` sieht eine Person die in den Räumen, an denen sie das Profil hat, und darunter.

**Sie sehen über Postzugang nicht:**

- Token, Passwörter oder Schlüssel. Sie liegen nie im Kern. Kein Weg führt sie von der Drohne zum Kern;
- den Inhalt der Postfächer. Die geholten Mails liegen bei `mail`. Wer sie liest, regeln die Rechte dort.

**Sie können nicht:**

- die Anmeldung einer anderen Person abbrechen (`cancelSignIn`). Sie können die Verbindung aber entfernen (`remove`);
- eine Verbindung, die Sie nicht angelegt haben, ohne Schreibrecht trennen (`disconnect`), und keine Verbindung ohne Schreibrecht neu anmelden (`signIn`).

Die Grenzen dieser Zusagen stehen im nächsten Abschnitt.

## Restrisiken

Dieser Abschnitt nennt, wogegen Postzugang nicht schützt. Lesen Sie ihn, bevor Sie Postzugang einführen.

### Angenommen: Gerätecode-Phishing

Wer Verbindungen anlegen darf, kann jede Nutzerin und jeden Nutzer von Microsoft 365 dazu bringen, das eigene Postfach in seinen Raum zu holen. Er ruft `connect` mit der fremden Adresse auf und gibt den Code weiter, etwa am Telefon. Gibt das Opfer den Code bei Microsoft ein und stimmt zu, ist das Postfach verbunden. Das Opfer muss kein i3cm-Konto haben und nicht zu Ihrer Organisation gehören.

- Die Hinweis-Mail macht das für das Opfer sichtbar. Sie nennt Mandant, Raum und die anfragende Person. Sie verhindert es nicht.
- Ein Login oder Name, der wie eine Domain aussieht, kann ein Mailprogramm in der Hinweis-Mail als Link anzeigen.
- Vergeben Sie `connector` nur an Personen, denen Sie das anvertrauen. Unterweisen Sie alle Personen: bei Microsoft nie einen Code eingeben, den man nicht selbst angefordert hat.

### Angenommen: Rechte am Raum

Wer Rechte am Raum hat, liest die Mails jedes dort verbundenen Postfachs. Wer die Verbindung schreiben darf, kann sie trennen, entfernen und neu anmelden; wer sie angelegt hat, kann sie trennen und entfernen. Wer in `mail` bestätigen darf, lässt Entwürfe in das Postfach legen.

- Die Drohne kann Raumrechte nicht prüfen und versucht es nicht. Sie verlässt sich auf den Kern und auf `mail`.
- Wer die Rechte eines Raums ändern kann, erweitert damit den Kreis der Leser aller dort verbundenen Postfächer. Die Inhaberin des Postfachs erfährt davon nichts.

### Die Verwaltung des Mandanten ist vertraut

Wer den Mandanten verwaltet, kann die Schutzmaßnahmen des Moduls umgehen. Postzugang setzt voraus, dass diese Personen vertrauenswürdig sind.

- **Rechte vergeben.** Die Verwaltung kann sich selbst Rechte an jedem Raum geben und liest dann die Mails der dort verbundenen Postfächer.
- **Token für die Imperson des Moduls.** Vor Kern 0.13.0-beta.6 kann die Verwaltung ein Token für das Konto `postzugang:system` ausstellen. Der Hook erkennt nur die Identität, nicht den Weg. Mit einem solchen Token lassen sich die Objekte des Moduls direkt schreiben, an allen Hooks vorbei.
- **`move` läuft an den Hooks vorbei.** Das Verschieben eines Objekts in einen anderen Raum löst keinen Hook aus. Wer eine Verbindung verschieben darf, ändert damit, wer sie sieht und bedient. Die Hinweis-Mail nennt weiter den Raum zur Zeit der Anmeldung. Verschieben Sie Objekte des Moduls nicht.
- **Sicht auf Gerätecodes.** Die Verwaltung liest den Code einer laufenden Anmeldung. Mit einem anderen Microsoft-Konto nützt er nichts: Die Drohne verlangt das Konto der Adresse.
- **Installierte Module.** Hooks anderer Module laufen in Aufträgen der Imperson mit deren Rechten. Installierte Module gelten als vertraut.

### Das Drohnenkonto

Wer das Token des benannten Drohnenkontos besitzt, kann dem Modul Meldungen schicken. Er kann einer Person den Code eines eigenen Anmeldeablaufs zeigen. Microsoft nennt auch dann „DavMail“; am Namen der Anwendung erkennt die Person den Unterschied nicht. In diesem Fall fehlt aber die Hinweis-Mail im Postfach, oder die Verbindung in i3cm wird nicht „Verbunden“. Mit dem Token des Drohnenkontos lässt sich außerdem Folgendes tun:

- **Mails einliefern.** Mit `mail:fetcher` sieht das Konto, welche Postfächer es bei `mail` gibt, und kann in alle Nachrichten einliefern. Die Mails dort lesen kann es nicht.
- **Ein Postfach anlegen lassen.** Für eine verbundene Verbindung kann er bei `mail` deren Postfach anlegen lassen, andere Postfächer nicht. Bis zur Fassung 0.14.0 des Moduls konnte er in jedem Raum leere Postfächer bei `mail` und Eingangskanäle bei `dms` anlegen.
- **Anstehende Ablagen lesen.** Die Drohne holt jeden Ablageauftrag samt Nachricht beim Modul `mail` ab. Wer das Token hat, kann dasselbe.
- **Ergebnisse von Ablagen melden.** Er kann Ablagen als erledigt oder gescheitert melden, ohne dass etwas abgelegt wurde.
- **Meldungen der Drohne fälschen.** Er kann Verbindungen als getrennt, abgelaufen oder verbunden melden und den Zustand des Holens setzen. Das Modul vertraut dem benannten Konto. Ein Token für ein Postfach erhält er so nicht.

Auf die Postfächer bei Microsoft greift er damit nicht zu: Die Token liegen bei der Drohne, nicht im Kern.

Behandeln Sie das Token des Drohnenkontos wie das Passwort aller verbundenen Postfächer. Geben Sie es nur dem Betreiber. Tauschen Sie es bei Verdacht.

### Kontoverwalter bei Microsoft

Wer in einem Microsoft-Verzeichnis Konten verwaltet, steht außerhalb von i3cm. Solche Personen können Kennwörter zurücksetzen, sich Zugriff auf Postfächer geben und Anmeldungen widerrufen. Sie können sich als eine Person anmelden und einen Code einlösen. Postzugang schützt nicht dagegen und bemerkt es nicht. Ändert die Microsoft-Administration den Anmeldenamen eines Postfachs, passt die Verbindung nicht mehr: Die Adresse einer Verbindung ist unveränderlich. Entfernen Sie die Verbindung und verbinden Sie neu.

### Der Zugriff ist breiter als die Nutzung

Das Token erlaubt Lesen und Schreiben aller Mails des Postfachs. Die Drohne nutzt davon das Lesen beim Holen, das Ablegen von Entwürfen, das Suchen des Entwurfsordners und die Hinweis-Mail. Wer die Drohne, ihr Secret und ihre Ablage zugleich übernimmt, hat den vollen Zugriff des Tokens auf alle verbundenen Postfächer. Senden gehört nicht zum angefragten Umfang.

### Trennen widerruft nicht bei Microsoft

Trennen und Entfernen löschen das Token nur bei der Drohne. Die Zustimmung bei Microsoft bleibt bestehen, bis jemand sie dort mit dem Konto des Postfachs entfernt. Weisen Sie Personen darauf hin (siehe [personen.md](personen.md)).

### Geholte Mails bleiben

Trennen und Entfernen löschen keine Mail bei `mail`. Wer Rechte am Raum hat, liest die geholten Mails weiter. Wird dieselbe Adresse später neu verbunden, übernimmt `mail` das verwaiste Postfach für die neue Verbindung. Die früher geholten Mails sind dann für die Leser der neuen Verbindung sichtbar. Löschen Sie das Postfach bei `mail`, wenn das nicht gewollt ist.

### Geholte Mails sind nicht löschbar

`mail` friert jede eingehende Mail beim Import ein. Ein Irrläufer oder Spam im Posteingang, den Microsoft nicht als Junk einsortiert hat, bleibt dauerhaft in `mail`; Junk und Papierkorb holt die Drohne nie. *Offene Frage:* Wie unerwünschte Mails aus Zugriff und Suche genommen werden, ohne sie zu löschen, ist noch nicht entschieden.

### Ausgefallene Drohne

Fällt die Drohne aus, ohne sauber zu enden, läuft DavMail im Werkzeug `work` weiter. Die Token aller eingespielten Verbindungen liegen dann weiter im Arbeitsspeicher und auf dem tmpfs des Werkzeugs, höchstens 24 Stunden. Ob DavMail nach dieser Frist sicher endet, ist nicht belegt. In dieser Zeit wirkt kein Trennen und kein Entfernen. Startet die Drohne wieder, holt sie die Token zurück und hält das Werkzeug an.

### Wofür die Drohne dem Kern vertraut

Die Drohne prüft jede Ablage selbst, aber mit Daten aus dem Kern.

- **Der Kern entscheidet, wer bestätigen darf.** Status, Zähler der Anmeldungen und Adresse der Verbindung kommen aus dem Kern. Ebenso, wer eine Ablage bestätigt hat und wann. Die Drohne verlangt nur, dass eine Bestätigung da und frisch ist.
- **Die Bindung an das Postfach hält die Drohne selbst.** Die ID des Postfachs bei `mail` steht in ihrer Ablage. Ein Auftrag für ein anderes Postfach scheitert, auch wenn der Kern ihn für diese Verbindung ausgibt.
- **Wer den Kern übernimmt** oder die Strecke zwischen Drohne und Kern mitliest und verändert, kann beliebige Nachrichten als Entwurf in jedes verbundene Postfach legen lassen. Er liest außerdem alle geholten Mails, denn die Drohne liefert sie an den Kern.
- **Er kann alle Token löschen lassen.** Meldet der Kern Verbindungen als getrennt oder neu angemeldet, verwirft die Drohne die Einträge. Die Personen melden sich dann neu an.
- Token, verschlüsselte Token und Passwörter gehen nie zum Kern.

### Nicht unterstützte Adressen

Die Drohne setzt Adressen nur ein, wenn sie einem festen Muster folgen:

- vor dem `@`: Kleinbuchstaben `a–z`, Ziffern, `.`, `_`, `+`, `-`;
- nach dem `@`: Kleinbuchstaben `a–z`, Ziffern, `.`, `-`, mit mindestens einem Punkt.

Nicht unterstützt sind damit:

- Anmeldenamen mit Apostroph (etwa `o'neil@…`);
- Gastkonten mit `#EXT#` im Anmeldenamen;
- Umlaute und andere Zeichen außerhalb von ASCII.

`connect` lehnt solche Adressen mit `pz.bad_address` ab. Großbuchstaben stören nicht: Das Modul schreibt die Adresse klein. Das Modul lässt vor dem `@` zusätzlich `%` zu, die Drohne nicht. Eine solche Anmeldung endet bei der Drohne mit `pz.bad_address`.

### Weitere Grenzen

- **Mehrere Verzeichnisse sind ungeprüft.** Liegen Verbindungen aus zwei Microsoft-Verzeichnissen vor, erneuert DavMail die Token über einen gemeinsamen Endpunkt von Microsoft. Ob das trägt, ist noch nicht mit echten Konten aus zwei Verzeichnissen belegt.
- **`importSince` und Adresse sind fest.** Für beide gibt es keine Operation zum Ändern. Wer mehr holen will, entfernt die Verbindung und verbindet neu.
- **Anmeldungen laufen nacheinander.** Eine Anmeldung belegt das Werkzeug `signin` bis zu ihrem Ende. Die Reihenfolge der Wartenden ist nicht zugesichert.
- **Eine Anmeldung unterbricht Holen und Ablagen.** Jede erfolgreiche Anmeldung startet das Werkzeug `work` kurz neu. Ablagen warten in dieser Zeit und werden wiederholt.
- **Keine Ablage und kein Holen während einer Anmeldung.** Solange eine Verbindung neu angemeldet wird, steht sie nicht auf `verbunden`. Ihre Ablagen scheitern dann endgültig.
- **Erneuerte Token können verloren gehen.** Stürzt das Werkzeug `work` ab, bevor die Drohne ein erneuertes Token zurückgeholt hat, kann die Verbindung `abgelaufen` werden. Dasselbe kann beim Trennen geschehen: Kann die Drohne die Token dreimal nicht zurückholen, hält sie das Werkzeug trotzdem an, damit das Token der getrennten Verbindung gelöscht wird. Die Person meldet sich dann neu an.
