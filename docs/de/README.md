# Postzugang

Auch auf Englisch: [../README.md](../README.md). Die englische Fassung ist maßgeblich; Architektur, Entscheidungen und Entwicklerreferenz gibt es nur dort.

Postzugang verbindet Microsoft-365-Postfächer mit i3cm. Eine Verbindung liegt in einem Raum. Die Drohne holt die Mails des Postfachs nur lesend in das Modul `mail`. Das Modul `mail` kann Entwürfe in das Postfach legen. Jede Ablage wird vorher in `mail` bestätigt, von einem Konto, das den Entwurf schreiben darf, Person oder Agent; ein Entwurf sendet nichts.

Diese Dokumentation beschreibt das Modul in der Fassung 0.11.0, das Wegmodul `mail-imap-proposal` in der Fassung 0.1.0 und die Drohne in der Fassung 0.5.1. Sie brauchen Kern 0.13.0-alpha.2 oder neuer.

## Umfang

- **Verbindungen in Räumen.** Wer in einem Raum Verbindungen anlegen darf, verbindet dort jedes Postfach, bei dem die Anmeldung bei Microsoft gelingt. Wer die Verbindung und die Mails sieht, regeln die Rechte des Raums.
- **Beliebig viele Postfächer.** Eine Person kann mehrere Postfächer verbinden. Die Adresse des Postfachs muss nicht die Adresse ihres i3cm-Kontos sein.
- **Beliebige Microsoft-Verzeichnisse.** Ein Mandant ist nicht mehr an ein Verzeichnis gebunden. Private Microsoft-Konten gehen weiter nicht.
- **Ein Postfach höchstens einmal je Mandant.** Wer ein Postfach mit anderen teilen will, tut das über die Rechte des Raums.
- **Mails holen.** Die Drohne liest die Ordner des Postfachs und übergibt jede Nachricht an `mail`. Im Postfach setzt, verschiebt und löscht sie dabei nichts.
- **Entwürfe ablegen.** Wie bisher, aber nur in das Postfach, das `mail` für die Verbindung angelegt hat.
- **Hinweis-Mail.** Nach jeder Anmeldung legt die Drohne eine Nachricht in den Posteingang des Postfachs. Ohne sie wird keine Verbindung „Verbunden“.
- **Geplant:** Senden über Microsoft. Es braucht zusätzlich das Recht `Mail.Send` und eine neue Zustimmung jeder Person.
- **Nicht enthalten:** Zugriff über ein delegiertes Konto, private Microsoft-Konten, Schreiben ins Postfach außer Entwürfen und der Hinweis-Mail.

## Teile

Eine **Drohne** ist in i3cm ein eigenes Programm, das neben dem Kern läuft und über ein eigenes Konto mit ihm spricht. Ein **Werkzeug** ist ein Container, den die Drohne für eine Aufgabe startet und wieder anhält.

| Teil | Aufgabe |
|---|---|
| Modul `postzugang` im Kern | Hält die Verbindungen und Anmeldungen als Objekte. Prüft, wer was darf. Enthält nie ein Token. |
| Drohne `i3cm-postzugang` | Eine je Mandant. Führt Anmeldungen durch, bewahrt die Token verschlüsselt auf, holt Mails, legt Entwürfe ab. |
| Werkzeug `signin` | Ein DavMail-Container für die Anmeldung per Gerätecode. Läuft nur während einer Anmeldung. |
| Werkzeug `work` | Ein DavMail-Container für die Arbeit mit den gespeicherten Token. Läuft, solange Mails geholt oder Entwürfe abgelegt werden. |
| Modul `mail` | Hält je Verbindung ein Postfach (`mail:Mailbox`) mit den geholten Mails und den Ablageaufträgen. |

Die Drohne steuert beide Werkzeuge über den i3cm-runner im jeweiligen Container. DavMail läuft im unveränderten Image.

## Wo liegt was

- **Im Kern, im Raum der Verbindung:** Adresse, Status, Zeitpunkte, das Microsoft-Verzeichnis und das Konto der Anmeldung, die ID des Postfachs bei `mail`, der Zustand des Holens, Fehlerkennungen.
- **Im Kern, im eigenen Raum der Person:** ihre Anmeldungen. Während einer Anmeldung steht dort kurz der Gerätecode.
- **Im Kern, bei `mail`:** die geholten Mails.
- **Bei der Drohne:** die Token, verschlüsselt in einer Datei (der Ablage). Das ist der einzige dauerhafte Ort für Token. Daneben liegt je Verbindung der Stand des Holens, ohne Inhalte.
- **In den Werkzeugen:** Token nur im Arbeitsspeicher und auf einem tmpfs, solange DavMail läuft.

## Inhalt

| Datei | Für wen | Inhalt |
|---|---|---|
| [personen.md](personen.md) | Personen | Postfach verbinden, neu anmelden, trennen, entfernen. Die Hinweis-Mail. Die Status. Widerruf bei Microsoft. |
| [mandant.md](mandant.md) | Verwaltung des Mandanten | Voraussetzungen, Einrichtung, Rechte, Übergang zwischen den Fassungen des Kerns, Sicht der Verwaltung, Restrisiken. |
| [betrieb.md](betrieb.md) | Betreiber | Container, Netze, Umgebung, Secret, Ablage, Holen, Sicherung, Herunterfahren, Logs, Fehlerkennungen, offene Punkte. |
