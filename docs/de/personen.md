# Postzugang für Personen

Sie verbinden ein Microsoft-365-Postfach mit einem Raum in i3cm. Danach holt i3cm die Mails dieses Postfachs und kann Entwürfe darin ablegen. Jede Ablage wird vorher in `mail` bestätigt, von einer Person oder einem Agenten, der den Entwurf schreiben darf.

Im Text kommt die **Drohne** vor. Das ist das Programm, das den Postzugang für Ihren Mandanten bedient: Es führt die Anmeldung durch, bewahrt den Zugang auf, holt die Mails und legt die Entwürfe ab. Das **Werkzeug** ist der Teil der Drohne, der mit Microsoft spricht.

Die Oberfläche von Postzugang gibt es deutsch und englisch. Diese Anleitung nennt die Bezeichnungen der deutschen Oberfläche.

## Was Sie brauchen

- Ein i3cm-Konto als Person.
- Das Recht, im gewünschten Raum Verbindungen anzulegen (Profil `postzugang:connector`). Die Verwaltung ordnet es zu.
- Die Anmeldedaten des Postfachs bei Microsoft. Das Postfach gehört zu einem Konto einer Organisation. Private Microsoft-Konten gehen nicht.

Die Adresse des Postfachs muss nicht die Adresse Ihres i3cm-Kontos sein. Sie können mehrere Postfächer verbinden, auch aus verschiedenen Microsoft-Verzeichnissen.

**Bedenken Sie vor dem Verbinden:** Wer Rechte am Raum hat, liest die Mails jedes dort verbundenen Postfachs. Wählen Sie den Raum danach aus.

## Postfach verbinden

Sie nennen beim Verbinden vier Angaben:

| Angabe | Bedeutung |
|---|---|
| Raum (`room`) | Der Raum, in dem die Verbindung liegt. Pflicht. |
| Adresse (`address`) | Der Anmeldename des Postfachs bei Microsoft, etwa `name@example.org`. Pflicht. i3cm schreibt ihn klein. Er lässt sich später nicht ändern. |
| Holen ab (`importSince`) | Mails ab diesem Zeitpunkt holt die Drohne. Pflicht. Der Zeitpunkt liegt in der Vergangenheit. Die Seite schlägt drei Tage zurück vor; für einen ersten Versuch genügen wenige Tage. Für die Suche im Postfach zählt nur das Datum. Er lässt sich später nicht ändern. |
| Bezeichnung (`label`) | Ein Anzeigename, eine Zeile, höchstens 200 Zeichen. Freiwillig. |

Die Operation heißt `connect`:

```
connect {"room": "<ID des Raums>", "address": "name@example.org", "importSince": "2026-11-04T00:00:00Z", "label": "Buchhaltung"}
```

Auf der Seite **Postzugang** fragt ein Formular die vier Angaben ab. Den Raum wählen Sie aus der Liste der Räume, die Sie lesen dürfen (ohne die Räume der Module); fehlt er dort, tragen Sie seine ID ein. Als „Holen ab“ schlägt sie den Tag vor drei Tagen vor; es zählt der Beginn des Tages (UTC). Mit **Verbinden** ruft sie `connect` auf.

Danach:

1. Öffnen Sie im Baum die Sicht **Verbindungen** und dort Ihre Verbindung. Darunter steht die Anmeldung; öffnen Sie sie. Solange sie läuft, lädt die Seite sich alle 5 Sekunden selbst neu.
2. Die Anmeldung zeigt zuerst „Wartet“ oder „Code wird angefordert“. Die Drohne bearbeitet eine Anmeldung zur Zeit. Sind andere vor Ihnen, warten Sie.
3. Sobald „Code eingeben“ erscheint, sehen Sie einen Code („Code“) und die Zeit, bis zu der er gilt („Gültig bis“). Der Code gilt höchstens 15 Minuten.
4. Öffnen Sie `https://microsoft.com/devicelogin`. Geben Sie den Code ein. Melden Sie sich mit dem Microsoft-Konto des Postfachs an.
5. Microsoft nennt die Anwendung **DavMail** und fragt nach Ihrer Zustimmung. Angefragt wird der Zugriff auf die Mails (Lesen und Schreiben) und eine dauerhafte Anmeldung. Senden von Mails ist nicht dabei.
6. Nach kurzer Zeit zeigt die Verbindung „Verbunden“. Im Posteingang des Postfachs liegt die Hinweis-Mail (siehe unten).
7. Kurz darauf legt das Modul `mail` ein Postfach für die Verbindung an, und die Drohne beginnt zu holen.

Den Link zu Microsoft zeigt i3cm fest an. Er kommt nie von außen. Geben Sie den Code nur auf der Seite von Microsoft ein.

Die Sicht **Verbindungen** zeigt jede Verbindung, die Sie lesen dürfen. Mit dem Profil `connector` sind das die in den Räumen, an denen Sie es haben, und darunter. Anmeldungen sehen Sie nur Ihre eigenen; die Verwaltung sieht alle. Beendete Anmeldungen verschwinden nach 30 Tagen.

### Wo Anmeldung und Code liegen

Die Verbindung liegt im gewählten Raum. Die Anmeldung mit dem Gerätecode liegt in Ihrem eigenen Raum im Modul. Den Code sehen nur Sie, die Verwaltung und die Drohne. Andere Personen mit Rechten am Raum der Verbindung sehen ihn nicht.

### Regeln bei der Anmeldung

- Melden Sie sich mit genau dem Konto an, dessen Adresse die Verbindung trägt. Ein anderes Konto lehnt die Drohne ab und verwirft die Anmeldung (`pz.upn_differs`).
- **Geben Sie den Code nicht weiter. Geben Sie bei Microsoft nie einen Code ein, den Sie nicht selbst angefordert haben.** Wer Ihnen einen Code nennt, will Ihr Postfach in seinen Raum holen.
- Sie können höchstens 5 Anmeldungen je Stunde starten, über alle Ihre Verbindungen zusammen.
- Mit **Abbrechen** (Operation `cancelSignIn`) beenden Sie eine laufende Anmeldung. Abbrechen kann nur, wer sie gestartet hat. Die Verbindung fällt auf den Stand davor zurück.
- Läuft der Code ab, endet die Anmeldung als „Abgelaufen“. Starten Sie dann neu.
- Wartet eine Anmeldung länger als 30 Minuten, ohne dass ein Code kommt, endet sie als „Abgelaufen“. Melden Sie das der Verwaltung: Die Drohne arbeitet dann vermutlich nicht.

### Ein Postfach höchstens einmal je Mandant

Ist die Adresse im Mandanten schon verbunden, lehnt `connect` mit `pz.mailbox_connected` ab. Die Meldung nennt weder den Raum noch die Verbindung. Fragen Sie, wer das Postfach verbunden hat, nach Rechten an dessen Raum.

Das gilt in jedem Zustand der anderen Verbindung, auch „Getrennt“, „Abgelaufen“ und „Fehler“. Erst wenn sie entfernt ist, wird die Adresse frei.

Eine Ausnahme: Eine Verbindung, die nie „Verbunden“ war und deren Anmeldung beendet ist, hält die Adresse nicht. Das nächste `connect` mit derselben Adresse löscht sie und legt eine neue an, gleich wer es aufruft. Eine vertippte oder fremde Adresse bleibt so nicht belegt.

### Die Hinweis-Mail im Postfach

Nach jeder erfolgreichen Anmeldung liegt eine ungelesene Nachricht im Posteingang des Postfachs. Sie kommt auch bei jeder erneuten Anmeldung.

- Absender: `i3cm Postzugang <postzugang@invalid>`
- Betreff: „Postfach mit i3cm verbunden“
- Text:

```
Achtung: Geben Sie bei Microsoft nur Codes ein, die Sie selbst angefordert haben.

Dieses Postfach wurde am <Datum und Zeit> (UTC) mit i3cm verbunden. i3cm holt ab jetzt die Mails dieses
Postfachs und kann Entwürfe darin ablegen.

Mandant: <Name des Mandanten>
Raum: <Name des Raums>
Angefordert von: <Name> (Login <Login>)

Wenn Sie das nicht veranlasst haben: Entziehen Sie den Zugriff unter
https://myaccount.microsoft.com im Abschnitt Apps. Die App heißt dort "DavMail".
```

Dazu gilt:

- „Angefordert von“ nennt die Person, die diese Anmeldung gestartet hat.
- Der einzige Link ist der feste zu Microsoft. Nichts darin kommt von außen.
- Die eingesetzten Werte enthalten nur Buchstaben, Ziffern, Leerzeichen und `.,-_@()'`, je höchstens 80 Zeichen. Fehlt ein Wert, steht dort „(unbekannt)“.
- Die Hinweis-Mail ist Pflicht. Kann die Drohne sie nach drei Versuchen nicht ablegen, wird die Verbindung nicht „Verbunden“, und die Drohne verwirft das neue Token. Bei einer erneuten Anmeldung gilt dann der vorige Zugang weiter.
- Die Drohne holt die Hinweis-Mail später mit, wie jede andere Mail.

**Finden Sie eine solche Nachricht, ohne dass Sie selbst verbunden haben, oder nennt sie einen fremden Raum oder eine fremde Person:** Entziehen Sie den Zugriff bei Microsoft (siehe unten) und melden Sie den Vorfall der Verwaltung. Die Hinweis-Mail zeigt ein untergeschobenes Verbinden. Sie verhindert es nicht.

### Wenn die Anmeldung scheitert, nachdem Sie den Code eingegeben haben

Dann kann Microsoft den Zugriff schon erteilt haben, obwohl i3cm ihn verworfen hat. Entfernen Sie die Anwendung DavMail bei Microsoft (siehe unten). Starten Sie danach neu.

## Erneut anmelden

Für eine vorhandene Verbindung startet `signIn` eine neue Anmeldung:

```
signIn {"id": "<ID der Verbindung>"}
```

- Aufrufen darf, wer die Verbindung bedienen darf. Das muss nicht die Person sein, die sie angelegt hat.
- Anmeldung und Code liegen im eigenen Raum der Person, die `signIn` aufruft.
- Die Verbindung bleibt beim Microsoft-Konto ihrer ersten Anmeldung. Ein anderes Konto lehnt i3cm ab. Ein anderes Postfach ist eine neue Verbindung.
- Scheitert die erneute Anmeldung, fällt die Verbindung auf den Stand davor zurück. Der vorige Zugang bleibt bei der Drohne.
- Nach dem Erfolg bestätigen Sie offene Ablagen erneut.

In der Sicht **Verbindungen** ruft die Schaltfläche **Erneut anmelden** an der Verbindung nach einer Rückfrage `signIn` auf.

## Mails holen

Nach der ersten erfolgreichen Anmeldung lässt die Drohne beim Modul `mail` ein Postfach für die Verbindung anlegen. Dorthin holt sie die Mails.

- **Nur lesend.** Die Drohne liest die Nachrichten. Sie setzt keine Markierung, verschiebt nichts und löscht nichts. Ungelesene Mails bleiben ungelesen.
- **Welche Ordner.** Alle außer Papierkorb, Junk, Entwürfe und Postausgang samt ihren Unterordnern.
- **Ab wann.** Ab dem Zeitpunkt, den Sie beim Verbinden genannt haben.
- **In kleinen Schritten.** Ein großes Postfach braucht viele Durchgänge. Neue Mails kommen zuerst. Ist alles geholt, sieht die Drohne etwa alle 5 Minuten nach.
- **Große Mails.** Die Drohne holt Nachrichten jeder Größe. Eine Nachricht über 16 MiB erscheint zuerst ohne Betreff, Absender und Text; eine Drohne des Moduls `mail` trägt sie später nach.
- **Wer die Mails sieht,** regeln die Rechte des Raums und das Modul `mail`.
- **Beim Trennen** endet das Holen. Die geholten Mails bleiben in `mail`. Nach einer erneuten Anmeldung setzt die Drohne dort fort, wo sie stand.
- **Geholte Mails bleiben unverändert.** `mail` friert jede eingehende Mail beim Import ein; dort kann sie niemand ändern oder löschen. Das gilt auch für unerwünschte Mails im Posteingang, die Microsoft nicht als Junk einsortiert hat. *Offene Frage:* Wie solche Mails aus Listen und Suche verschwinden, ohne gelöscht zu werden, ist noch nicht entschieden.

Der Zustand des Holens steht an der Verbindung (`importState`):

| Zustand (Anzeige) | Bedeutung |
|---|---|
| `aus` (Aus) | Noch nichts geholt, oder das Holen ist pausiert. |
| `läuft` (Läuft) | Ein Durchgang ist noch nicht am Ende. |
| `fertig` (Aktuell) | Alles bis jetzt ist geholt. |
| `fehler` (Fehler) | `mail` hat mindestens eine Nachricht abgewiesen, oder die Drohne musste das Holen anhalten. Die Kennung steht unter „Fehler beim Holen“. Neue Mails holt die Drohne trotzdem weiter. Abgewiesene Nachrichten versucht sie nach 1 Stunde, nach 4 Stunden und danach täglich erneut. |

Die Sicht **Verbindungen** zeigt ihn an der Verbindung als „Holen“, dazu „Fehler beim Holen“.

### Das Holen pausieren

Sie können das Holen eines Postfachs eine Zeit lang anhalten, ohne es zu trennen. Die Anmeldung bleibt bestehen, Sie brauchen danach keinen neuen Code.

1. Wählen Sie an der Verbindung **Holen pausieren**. Das darf, wer die Verbindung bedienen darf oder sie angelegt hat, und die Verwaltung.
2. Nach wenigen Sekunden holt die Drohne keine Mails mehr. Die Verbindung bleibt „Verbunden“ und zeigt, seit wann sie pausiert ist. Entwürfe werden weiter abgelegt.
3. Wählen Sie **Holen fortsetzen**, wenn wieder Mails hereinkommen sollen. Das darf, wer die Verbindung bedienen darf. Nach ein bis zwei Minuten macht die Drohne dort weiter, wo sie aufgehört hat, und holt nach, was inzwischen eingegangen ist.

Beispiel: Der Raum „Buchhaltung 2026“ soll abgeschlossen werden. Jemand pausiert das Holen des Postfachs darin, dann wird der Raum abgeschlossen. Ist er wieder offen, wählt die Person **Holen fortsetzen**, und die Mails aus dieser Zeit kommen herein.

Eine neue Anmeldung beendet die Pause nicht. Dauert eine Pause Monate, kann Microsoft die Anmeldung verfallen lassen; dann melden Sie sich neu an.

## Entwürfe ablegen

Die Drohne legt einen Entwurf nur ab, wenn alle diese Punkte gelten:

- Die Verbindung ist „Verbunden“.
- Das Ziel ist das Postfach, das `mail` für diese Verbindung angelegt hat. In ein anderes Postfach legt die Drohne nie ab.
- Jemand hat die Ablage bestätigt. Wer bestätigen darf, entscheidet das Modul `mail` nach den Rechten des Raums: jedes Konto, das den Entwurf schreiben darf, auch ein Agent. Es muss nicht die Person sein, die verbunden hat.
- Die Bestätigung ist höchstens 7 Tage alt.
- Seit der Bestätigung gab es keine neue Anmeldung. Nach einer neuen Anmeldung bestätigen Sie offene Ablagen erneut.

Solange eine neue Anmeldung läuft, sind Ablagen nicht möglich. Das gilt auch, wenn die Anmeldung nur begonnen wurde. Ablagen, die in dieser Zeit an der Reihe sind, scheitern endgültig; hatte ein früherer Versuch schon begonnen, endet die Ablage als unklar, und Sie sehen im Postfach nach. Dasselbe gilt in den ersten Minuten nach dem ersten Verbinden, solange `mail` das Postfach noch nicht angelegt hat.

Nach einem Neustart der Drohne oder ihres Werkzeugs kann die erste Ablage einige Minuten warten. i3cm versucht es von selbst erneut. Meldet sich eine andere Person gerade an, kann eine Ablage ebenfalls kurz warten.

## Trennen

**Trennen** (Operation `disconnect`) löscht das Token bei der Drohne. Die Verbindung bleibt als Objekt bestehen und hält die Adresse weiter.

1. Starten Sie **Trennen** an der Verbindung. Trennen darf, wer die Verbindung bedienen darf oder sie angelegt hat.
2. Der Status wird „Wird getrennt“. Die Drohne löscht das Token aus ihrer Ablage und aus dem Werkzeug. Das dauert in der Regel unter einer Minute, bei Störungen des Werkzeugs einige Minuten.
3. Danach steht der Status auf „Getrennt“. i3cm erinnert an den Widerruf bei Microsoft.

Eine laufende Anmeldung endet beim Trennen. Das Holen endet. Die geholten Mails bleiben.

Später verbinden Sie mit `signIn` wieder.

## Entfernen

**Entfernen** (Operation `remove`) löscht das Token wie beim Trennen. Danach löscht i3cm auch die Verbindung mit ihren Anmeldungen. Die Drohne löscht ihren Stand des Holens.

Der Status steht kurz auf „Wird entfernt“. Dann ist die Verbindung weg, und die Adresse ist frei. Sie können dasselbe Postfach später neu verbinden, auch in einem anderen Raum.

Die geholten Mails und das Postfach bei `mail` löscht Postzugang nicht. Verbindet jemand dieselbe Adresse später neu, übernimmt `mail` dieses Postfach für die neue Verbindung. Die früher geholten Mails liegen dann wieder darin.

Auch nach dem Entfernen müssen Sie bei Microsoft widerrufen (siehe unten). i3cm erinnert Sie dann nicht mehr daran.

Entfernen darf, wer die Verbindung bedienen darf oder sie angelegt hat, und die Verwaltung.

## Bei Microsoft widerrufen

Trennen und Entfernen löschen das Token nur in i3cm. Microsoft erfährt davon nichts. Eine Kopie des Tokens bliebe bei Microsoft gültig, bis es verfällt oder widerrufen wird. Widerrufen Sie deshalb nach dem Trennen und nach dem Entfernen auch dort:

1. Melden Sie sich unter `https://myaccount.microsoft.com` mit dem Konto des Postfachs an.
2. Öffnen Sie den Abschnitt Apps.
3. Entfernen Sie die Anwendung **DavMail**.

Hinweise:

- Den Namen und Ort dieser Einstellungen legt Microsoft fest. Er kann sich ändern. Fragen Sie im Zweifel die Administration Ihres Microsoft-Verzeichnisses.
- Verwenden Sie DavMail auch selbst, etwa auf Ihrem Rechner, trifft der Widerruf auch diese Nutzung. Sie melden sich dort danach neu an.
- Bei Verdacht auf Missbrauch: Lassen Sie zusätzlich alle Sitzungen des Microsoft-Kontos abmelden und ändern Sie das Passwort.

## Die Status der Verbindung

| Status (Anzeige) | Bedeutung | Was Sie tun |
|---|---|---|
| `getrennt` (Getrennt) | Es wird nichts mehr geholt oder abgelegt. Nach dem Trennen oder nach einer ersten Anmeldung, die nicht gelang. | Bei Bedarf neu anmelden. Nach dem Trennen: bei Microsoft widerrufen. |
| `anmeldung` (Anmeldung läuft) | Eine Anmeldung läuft. | Code bei Microsoft eingeben oder die Anmeldung abbrechen. |
| `verbunden` (Verbunden) | Die Drohne hält ein gültiges Token. Holen und Ablagen sind möglich. | Nichts. |
| `abgelaufen` (Abgelaufen) | Das Token gilt nicht mehr, oder die Drohne hat keines mehr. Gründe: Microsoft hat es widerrufen oder verfallen lassen, das Passwort wurde geändert, die Ablage der Drohne ging verloren. | Erneut anmelden. Bis dahin trägt die Verbindung eine Aufgabe für die Person, die das Postfach verbunden hat. |
| `fehler` (Fehler) | Die Drohne konnte das Token mehrfach nicht erneuern, aus einem anderen Grund als Ablauf. Die Kennung steht unter „Letzter Fehler“. | Erneut anmelden. Bis dahin trägt die Verbindung eine Aufgabe für die Person, die das Postfach verbunden hat. Hilft das nicht: die Verwaltung fragen und die Kennung nennen. |

In `anmeldung` können Sie keine neue Anmeldung starten. Nach dem Trennen oder Entfernen löscht die Drohne das Token, meist binnen einer Minute. Bis dahin antwortet eine neue Anmeldung mit `pz.busy`, und eine zu entfernende Verbindung steht noch als `getrennt` in der Liste.

Hat die Drohne das Token nach einem Tag noch nicht gelöscht, trägt die Verbindung die Aufgabe „Postfach <Adresse>: Zugriff bei Microsoft entziehen“. Widerrufen Sie den Zugriff dann selbst, wie oben beschrieben, und schließen Sie die Aufgabe.

Die Aufgabe heißt „Postfach <Adresse>: neu anmelden“ und ist der Person zugewiesen, die das Postfach verbunden hat. Sie verschwindet von selbst, wenn die Anmeldung gelungen ist oder wenn Sie die Verbindung trennen oder entfernen. Sie abzuschließen, ersetzt die Anmeldung nicht: Sie wird innerhalb einer Stunde wieder geöffnet. Ob Sie sie in Ihrer Aufgabenliste finden, hängt von der Fassung von `tasks` und von Ihren Rechten am Raum der Verbindung ab.

Ein Netzausfall allein ändert den Status nicht. Holen und Ablage warten dann und werden wiederholt.

Ein Konto, das deaktiviert wird oder dessen Adresse sich ändert, trennt keine Verbindung mehr. Die Verbindung gehört zum Raum, nicht zur Person.

„Letzter Fehler“ an der Verbindung und „Ergebnis“ an der Anmeldung zeigen ein Paar aus Klasse und Kennung, etwa `{"class":"target","code":"pz.upn_differs"}`. Die Kennungen stehen unten. Ein Fehler beim Holen steht stattdessen unter „Fehler beim Holen“, mit der Klasse `import`. Die Verbindung bleibt dabei „Verbunden“.

## Die Status einer Anmeldung

| Status (Anzeige) | Bedeutung |
|---|---|
| `wartet` (Wartet) | Die Drohne hat die Anmeldung noch nicht begonnen. |
| `angefordert` (Code wird angefordert) | Die Drohne startet das Werkzeug und fordert den Code an. |
| `code` (Code eingeben) | Der Code steht bereit. |
| `fertig` (Fertig) | Die Anmeldung ist gelungen. |
| `abgelaufen` (Abgelaufen) | Der Code lief ab, oder die Drohne wurde neu gestartet. |
| `abgelehnt` (Abgelehnt) | Die Drohne hat die Anmeldung verworfen. Die Kennung steht unter „Ergebnis“. |
| `abgebrochen` (Abgebrochen) | Die Anmeldung wurde abgebrochen, oder die Verbindung wurde getrennt oder entfernt. |

Nach dem Ende einer Anmeldung löscht i3cm den Code aus dem Objekt.

## Häufige Meldungen

| Kennung | Bedeutung | Was Sie tun |
|---|---|---|
| `pz.person_required` | Ihr Konto ist deaktiviert oder kein Personenkonto. | Verwaltung fragen. |
| `pz.bad_params` | Eine Angabe fehlt oder ist falsch: `room`, `importSince` (fehlt, unlesbar oder in der Zukunft) oder `id`. | Aufruf prüfen. |
| `pz.bad_address` | Die Adresse folgt nicht dem unterstützten Muster. | Adresse prüfen. Sonst die Verwaltung fragen. |
| `pz.not_allowed` | Sie dürfen in diesem Raum keine Verbindungen anlegen oder diese nicht ändern, oder der Raum ist abgeschlossen. | Die Verwaltung um das Recht bitten oder darum, den Raum zu öffnen. |
| `room.protected` | Der Raum der Verbindung ist abgeschlossen (gegen Schreiben geschützt). | Nach dem Öffnen noch einmal versuchen. |
| `pz.mailbox_connected` | Das Postfach ist im Mandanten schon verbunden. | Fragen, wer es verbunden hat, und um Rechte an dessen Raum bitten. |
| `pz.not_found` | Das Objekt gibt es nicht, oder Sie dürfen es nicht bedienen. Beide Fälle haben absichtlich dieselbe Antwort. | ID und Rechte prüfen. |
| `pz.no_drone` | Für den Mandanten ist keine Drohne benannt. | Verwaltung fragen. |
| `pz.sign_in_running` | Für dieses Postfach läuft schon eine Anmeldung. | Code eingeben oder abbrechen. |
| `pz.busy` | Die Verbindung wird gerade getrennt oder entfernt, oder derselbe Aufruf lief zweimal zugleich. | Kurz warten. |
| `pz.too_many_signins` | Mehr als 5 Anmeldungen in einer Stunde. | Eine Stunde warten. |
| `pz.broken_space` | Ihr eigener Raum für Anmeldungen fehlt. | Verwaltung fragen. |
| `pz.upn_differs` | Angemeldet wurde ein anderes Microsoft-Konto als das der Adresse. | Mit dem richtigen Konto neu anmelden. DavMail bei Microsoft für das falsche Konto entfernen. |
| `pz.personal_account` | Sie haben ein privates Microsoft-Konto benutzt. | Mit einem Konto einer Organisation anmelden. |
| `pz.code_expired` | Der Code lief ab. | Neu anmelden. |
| `pz.signin_failed` | Microsoft hat die Anmeldung nicht abgeschlossen, oder das Netz fiel aus. | Neu anmelden. |
| `pz.notice_failed`, `pz.notice_login` | Die Hinweis-Mail ließ sich nicht in das Postfach schreiben. Die Drohne hat das neue Token verworfen. | Neu anmelden. DavMail bei Microsoft entfernen, wenn es beim Scheitern bleibt. |
| `invalid_grant` | Microsoft hat den Zugriff beendet, etwa nach einem Widerruf oder einer Kennwortänderung. | Erneut anmelden. |
| `pz.refresh_failed` | Microsoft erneuerte das Token mehrfach nicht. | Erneut anmelden. |
| `pz.no_entry` | Die Drohne hat das Token nicht mehr. | Erneut anmelden. |
| `pz.cancelled`, `pz.disconnected`, `pz.removed` | Die Anmeldung wurde abgebrochen, die Verbindung getrennt oder entfernt. | Nichts. |
| `pz.drone_restarted` | Die Drohne wurde während Ihrer Anmeldung neu gestartet. | Neu anmelden. |
| `pz.done_refused` | Der Kern nahm den Abschluss nicht an. Gründe: Der Code war inzwischen abgelaufen, oder das Microsoft-Konto ist ein anderes als bei der ersten Anmeldung dieser Verbindung. Die Drohne hat das neue Token verworfen; bei einer erneuten Anmeldung gilt der bisherige Zugang weiter. | Neu anmelden. Bleibt es dabei: Verwaltung fragen. |
| `pz.scopes` | Microsoft erteilte andere Rechte als angefragt. | Verwaltung fragen. |
| `pz.second_code`, `pz.signin_start`, `pz.start_refused` | Eine Störung bei der Drohne oder ihrem Werkzeug. | Neu anmelden. Bleibt es dabei: Verwaltung fragen. |
| Feld `importError` | Das Holen meldet einen Fehler, etwa `pz.import_refused`: `mail` oder der Mailserver hat eine Nachricht abgewiesen. | Verwaltung fragen und die Kennung nennen. |

Alle anderen Kennungen nennen Sie der Verwaltung. Der Betreiber findet sie in [betrieb.md](betrieb.md).

