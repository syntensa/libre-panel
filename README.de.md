<p align="right"><sub><a href="README.md">English</a> · <b>Deutsch</b></sub></p>

<p>
  <picture>
    <source media="(max-width: 600px)" srcset="docs/images/hero-phone-de.png">
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/media/hero-de.png">
    <img src="docs/media/hero-de.gif" width="100%" alt="Libre Panel 1.0. Die Werte deines PCs als bewegtes Licht. Auf dem kleinen Display im PC-Gehäuse. Und jetzt auf deinem Handy. Drei Geräte in einem weichen Licht: das 9,2-Zoll-Panel mit dem, was gerade läuft, der Uhrzeit, vier Lüftern und leuchtenden Ringen für CPU, GPU und RAM; darüber ein Tablet mit jedem Kern, den Temperaturen, den Laufwerken und den Prozessen; und daneben hochkant ein Handy mit der Bildrate eines Spiels">
  </picture>
</p>

<p align="center">
  Libre Panel steuert die kleinen USB-Systemmonitor-Panels, die als TURZX, Turing Smart Screen,
  WeAct, Kipye und unter vielen anderen Namen verkauft werden, und jetzt auch ein altes Handy oder
  ein Tablet, bis zu vier zugleich: Prozessor, Grafikkarte, Lüfter, Netzwerk, was gerade läuft und
  das Wetter. Es läuft sofort, unter Windows und Linux, ohne Konto und ohne Cloud.
</p>

<p align="center">
  <a href="https://syntensa.github.io/libre-panel/de/"><img src="docs/images/button-live-de.png" width="253" alt="Live ausprobieren: der echte Renderer von Libre Panel, im Browser"></a>
  <a href="https://github.com/syntensa/libre-panel/releases/latest"><img src="docs/images/button-windows-de.png" width="260" alt="Download für Windows: das Setup, für Windows 10 und 11, 64 Bit"></a>
  <a href="https://github.com/syntensa/libre-panel/releases/latest"><img src="docs/images/button-linux-de.png" width="236" alt="Download für Linux: das AppImage, x86-64"></a>
  <br>
  <sub>
    <a href="https://github.com/syntensa/libre-panel/releases/latest">Portables Zip</a> ·
    <a href="https://github.com/syntensa/libre-panel/releases/latest">Linux-Tarball</a> ·
    <a href="#mit-python">Mit Python</a> ·
    <a href="CHANGELOG.md">Was ist neu</a> ·
    <a href="https://syntensa.github.io/libre-panel/de/">Website</a>
  </sub>
</p>

<p align="center">
  <a href="https://github.com/syntensa/libre-panel/releases/latest"><img alt="Neuestes Release" src="https://img.shields.io/github/v/release/syntensa/libre-panel?color=2EE6D6&labelColor=0A0E13"></a>
  <a href="https://github.com/syntensa/libre-panel/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/syntensa/libre-panel/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="Lizenz: GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-A3AEFF?labelColor=0A0E13"></a>
  <img alt="Windows und Linux" src="https://img.shields.io/badge/runs_on-Windows%20%C2%B7%20Linux-E0A8FF?labelColor=0A0E13">
</p>

<p align="center">
  <b>
    <a href="#neu-in-10-dein-handy-ist-ein-panel">Neu in 1.0</a> ·
    <a href="#live-ausprobieren">Live ausprobieren</a> ·
    <a href="#funktionen">Funktionen</a> ·
    <a href="#die-app">Die App</a> ·
    <a href="#themes">Themes</a> ·
    <a href="#unterstützte-panels">Panels</a> ·
    <a href="#installation">Installation</a> ·
    <a href="#datenschutz">Datenschutz</a> ·
    <a href="#faq">FAQ</a> ·
    <a href="#dokumentation">Doku</a>
  </b>
</p>

<p align="center">
  <sub><b>Läuft mit</b> Turing / TURZX · Turing Smart Screen · JONSBO · Waveshare · WeAct ·
  Kipye · UsbPCMonitor · XuanFang · Lian Li · Thermalright · BeadaPanel · NZXT Kraken ·
  Thermaltake · AIGO · Valkyrie · <a href="#unterstützte-panels">alle Panels</a></sub>
</p>

## Neu in 1.0: dein Handy ist ein Panel

<p><img src="docs/images/phone-steps-de.png" width="100%" alt="Drei Schritte auf einer Linie aus Licht. 1: die Einstellungen der App mit einem QR-Code, der Adresse http://192.168.0.10:8766/ und einem Code zum Tippen. 2: ein Handy, das die Adresse geöffnet hat, mit dem Knopf Jetzt starten. 3: das Handy als Panel, mit der Erde, die sich dreht, vier Uhren und dem Mond"></p>

Ein altes Handy oder ein Tablet zeigt die Bildschirme von Libre Panel in seinem Browser, im
Vollbild, quer oder hochkant. Installiert wird darauf nichts.

1. **Code anzeigen**: *Einstellungen → Panel → Handy oder Tablet als Panel → Code anzeigen*.
2. **Scannen**: die Kamera des Handys darauf richten, die Adresse öffnen und auf *Jetzt starten*
   tippen.
3. **Fertig.** Das Handy zeichnet die Bildschirme selbst, darum gleiten sie wie auf einem Panel im
   Videomodus, während der PC nur die Messwerte schickt.

<table>
<tr>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#phones"><img src="docs/images/tile-phones.png" width="100%" alt="Ein Tablet mit Lumen v2 und ein Handy mit Terra, der Erde, die sich dreht, beide als Panel des PCs"></a><br>
<b>Ein Panel wie jedes andere</b><br>
<sub>Mit eigenem Theme, den Hinweisen und dem Licht, allein oder neben deinen anderen Panels.</sub></td>
<td width="50%" valign="top"><a href="docs/CONFIGURATION.md#the-phone-or-tablet-as-a-monitor"><img src="docs/images/tile-monitor.png" width="100%" alt="Ein Fenster des Desktops, halb auf dem Monitor des PCs und halb auf einem Tablet daneben"></a><br>
<b>Oder ein kabelloser Monitor</b><br>
<sub>Ein zweiter Desktop, ein Monitor, ein Fenster oder ein Video, als Videostrom mit kurzer Verzögerung.</sub></td>
</tr>
</table>

**Für Android gibt es auch eine App**, für das, was ein Browser nicht kann: das Panel als
Bildschirmschoner, während das Gerät lädt, oder als Startbildschirm eines alten Handys; die
Helligkeit des Geräts folgt der des Panels; und sie findet den PC unter einer neuen Adresse
wieder. Sie ist die `.apk` des [Releases](https://github.com/syntensa/libre-panel/releases/latest),
für Android 6 und neuer, und spricht nur mit deinem PC
([Anleitung](docs/ANDROID.md#installing-it), englisch).

Es ist aus, bis du das erste Gerät koppelst, und geht nur im Heimnetz, dort unverschlüsselt
([was genau](docs/CONFIGURATION.md#a-phone-or-tablet-as-a-panel), englisch). Die App lief auf
einem Pixel 11 Pro, im WLAN und mit einem Windows-PC. Noch nicht auf echten Geräten ausprobiert:
deren Browser, iPhones und iPads und der kabellose Monitor. [Wie es bei dir
läuft](https://github.com/syntensa/libre-panel/issues), hilft dem Projekt weiter.

**Auch neu:** Dein KI-Assistent [gestaltet Themes](#mach-es-zu-deinem) nach dem, was du ihm sagst, und
ein USB-Mitschnitt, [gelesen in deinem Browser](https://syntensa.github.io/libre-panel/de/capture/),
sagt, welches Protokoll ein unbekanntes Panel spricht. [Alles zu 1.0](CHANGELOG.md) (englisch).

## Live ausprobieren

<p><a href="https://syntensa.github.io/libre-panel/de/"><img src="docs/images/live-panels.png" width="100%" alt="Lumen v2, das eigene Theme von Libre Panel, auf jedem Panel, das das Live-Panel anbietet, jedes in seinem Rahmen: eine 9,2-Zoll-Leiste mit dem, was läuft, der Uhrzeit über der Last der letzten Minute, den Lüftern und leuchtenden Ringen für CPU, GPU und RAM; darunter das 12,3-Zoll- und das 5-Zoll-Panel; daneben das runde 2,1-Zoll-Panel mit seinen Ringen um die Uhrzeit, das 3,5-Zoll-Panel, der 0,96-Zoll-Stick mit der Uhrzeit und einem Ring und eine Leiste hochkant"></a></p>

**Das Panel auf der [Website](https://syntensa.github.io/libre-panel/de/) ist kein Video.** Es ist
der eigene Renderer von Libre Panel, als WebAssembly gebaut, und zeichnet in deinem Browser. Wähle
ein Theme und ein Panel, vom 0,96"-Stick bis zum 12,3", rund oder hochkant, und schiebe die Last
hoch, bis der Prozessor zu heiß wird und der Rand des Panels rot pulsiert, wie auf dem echten.

## Funktionen

<table align="center">
<tr>
<td width="33%" align="center" valign="top"><a href="#alles-ist-dabei"><img src="docs/images/icon-check.svg" width="56" height="56" alt=""></a><br>
<b>Läuft sofort</b><br>
<sub>Kein anderes Programm nötig.</sub></td>
<td width="33%" align="center" valign="top"><a href="#die-app"><img src="docs/images/icon-blocks.svg" width="56" height="56" alt=""></a><br>
<b>Selbst gestalten</b><br>
<sub>35 Module, ein Look, dein Theme.</sub></td>
<td width="33%" align="center" valign="top"><a href="#datenschutz"><img src="docs/images/icon-lock.svg" width="56" height="56" alt=""></a><br>
<b>Privat von Grund auf</b><br>
<sub>Kein Konto, keine Telemetrie.</sub></td>
</tr>
</table>

Jedes Bild ist Libre Panel selbst, mit Demo-Werten. Eine Kachel öffnet ihren Clip auf der Website.

### Auf dem Panel

<table>
<tr>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#video-mode"><img src="docs/images/tile-video-mode.png" width="100%" alt="Lumens leuchtende Ringe für CPU, GPU und RAM aus der Nähe"></a><br>
<b>Videomodus</b><br>
<sub>Bis zu 50 Bilder pro Sekunde: Zahlen zählen, Ringe gleiten, und Lüfter drehen sich.</sub></td>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#light"><img src="docs/images/tile-light.png" width="100%" alt="Lumen v2 mit seinem Licht hinter den Karten, die Ringe von einem Arbeitsschub hochgetrieben"></a><br>
<b>Bewegtes Licht</b><br>
<sub>Ein weiches Licht zieht hinter den Karten über all deine Panels und wird mit der Last wärmer.</sub></td>
</tr><tr>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#transitions"><img src="docs/images/tile-transitions.png" width="100%" alt="Die Verwandlung auf halbem Weg: die Uhrzeit und die Ringe von Lumen v2 unterwegs zu ihren Plätzen in Arena v2"></a><br>
<b>Übergänge</b><br>
<sub>Bei der Verwandlung fliegt, was beide Bildschirme zeigen, an seinen neuen Platz und in seine neue Größe.</sub></td>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#screens"><img src="docs/images/tile-screens.png" width="100%" alt="Encore, der Bildschirm für Musik: das Cover groß, seine Farben hinter dem Titel"></a><br>
<b>Bildschirme</b><br>
<sub>Für Musik, das Wetter und die Uhrzeit: Encore, Nimbus und Almanac.</sub></td>
</tr>
</table>

<details>
<summary><b>Mehr auf dem Panel</b>: Karten, Hinweise, die Abfolge, und jedes in ein paar Sätzen</summary>
<br>

<table>
<tr>
<td width="33%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#cards"><img src="docs/images/tile-cards.png" width="100%" alt="Lumens Kartenplatz mit dem Wetter: jetzt und die nächsten Stunden"></a><br>
<b>Karten</b></td>
<td width="33%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#notices"><img src="docs/images/tile-notices.png" width="100%" alt="Die Lautstärke über Lumen als Ring, der sich füllt, die Zahl darin"></a><br>
<b>Hinweise</b></td>
<td width="33%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#screens-in-turn"><img src="docs/images/tile-screens-in-turn.png" width="100%" alt="Nimbus, der Bildschirm für das Wetter: jetzt, die nächsten Stunden und die nächsten Tage"></a><br>
<b>Abfolge</b></td>
</tr>
</table>

- **Videomodus.** TURZX-USB-Panels haben einen Videodecoder, und Libre Panel füttert ihn mit bis zu
  50 Bildern pro Sekunde: Zahlen zählen zum nächsten Messwert, Verläufe scrollen mit jedem Bild ein
  Stück weiter, und Lüfter drehen mit ihrer echten Drehzahl. Standard sind 25, flüssig und für den
  PC deutlich leichter; die anderen USB- und COM-Port-Panels bekommen Standbilder, gesendet nur dort,
  wo sich etwas ändert.
- **Bewegtes Licht.** Lumen, Arena und Encore gibt es in einer zweiten Version mit weichen
  Lichtflecken, die hinter den Karten treiben, über alle deine Panels wie über eins, und wärmer
  werden, während der PC arbeitet; bei Encore nehmen sie die Farben des Covers an. Auf jedem Theme
  atmet das Ende eines Rings, der neueste Punkt eines Verlaufs schlägt mit jedem Messwert, und das
  Cover leuchtet. Jede Art lässt sich unter *Einstellungen → Panel → Bewegtes Licht* abschalten.
- **Übergänge.** Die *Verwandlung* bringt, was beide Bildschirme zeigen (die Uhrzeit, einen Ring, das
  Cover, das Logo eines Spiels), an seinen neuen Platz, sogar von einem Panel zum anderen. Bei der
  *Kaskade* steigen die neuen Karten nacheinander herein, ein *Komet* fliegt hinüber, ein *Portal*
  öffnet sich. Mit mehr als einem Panel laufen Schübe, Wischer und die Lichtlinie über alle.
- **Bildschirme.** **Encore** hat das Cover groß und seine Farben hinter dem ganzen Bildschirm,
  **Nimbus** die nächsten Tage und den Mond, **Almanac** den Monat und **Almanac Analog** einen
  gleitenden Sekundenzeiger. Encore übernimmt, solange ein Titel läuft, und Almanac, wenn du
  weggehst, oder sie wechseln sich ab: fünf Minuten dies, zehn Minuten das, und wieder von vorn.
- **Karten.** Ein Kartenfach auf Lumen, mehrere Karten: was läuft, das Wetter mit den nächsten
  Stunden, der Tag, ein Zifferblatt, der Mond oder deine Termine. Die erste, die etwas zu zeigen
  hat, ist zu sehen, oder sie wechseln sich ab, jede für ihre Minuten.
- **Hinweise.** Dreh an der Lautstärke, und sie erscheint über jedem Bildschirm, als *Leiste*, als
  *Pegel*, als *Ring* oder *Groß*. Ein neuer Titel, ein Sensor über einer Grenze, die du festlegst,
  ein angesteckter Controller (Windows) und deine eigenen Skripte
  (`libre-panel notify "Rendern fertig"`) bekommen kurze Hinweise in den Farben des Themes.
</details>

### Beim Spielen und Arbeiten

<table>
<tr>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#game"><img src="docs/images/tile-game.png" width="100%" alt="Arena im Spielmodus: die Bildrate groß, ihr 1%-Tief und die Framezeit"></a><br>
<b>Spielmodus</b><br>
<sub>Ein Auftritt für jedes Spiel, die Bildrate mit ihren Tiefs und ein Rundenbericht.</sub></td>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#ai"><img src="docs/images/tile-agents.png" width="100%" alt="Agents: Claude Code bei der Arbeit, mit den Kosten des Tages und dem Verbrauch von fünf Stunden und sieben Tagen"></a><br>
<b>KI-Aktivität</b><br>
<sub>Was Claude Code und Codex gerade tun, was der Tag gekostet hat, wie viel der Limits verbraucht ist.</sub></td>
</tr>
</table>

<details>
<summary><b>Mehr zu beidem</b>: welche Launcher, woher die Bildrate kommt, der Rundenbericht</summary>
<br>

- **Spielmodus.** Starte ein Spiel, und der Bildschirm schließt sich zu einer Linie, sein Name
  leuchtet auf, und **Arena** öffnet sich: die FPS mit jedem Frame, wie er gemessen wurde, das
  1-%-Low, die Frametime und wer sie bremst. Das Spiel kommt aus deinem Launcher (Steam, Epic, GOG,
  Ubisoft Connect, EA app, Battle.net, Xbox-App, Heroic, Lutris und mehr), die FPS von PresentMon,
  RTSS oder MangoHud. Jedes Spiel kann [sein eigenes Theme](docs/CONFIGURATION.md#a-theme-for-a-game)
  haben.
- **Der Rundenbericht**, wenn du ihn einschaltest, vergleicht eine Runde mit deinen letzten zehn: die
  Lows, der längste Frame, was gebremst hat und wie warm es wurde.
- **KI-Aktivität.** Arbeitet, wartet auf dich oder ruht, mit dem Werkzeug bei der Arbeit, den Kosten
  des Tages und wie viel von den Limits des Abos verbraucht ist. Auf Lumen kommt die KI-Karte von
  selbst, während eines davon arbeitet; **Agents** gibt ihnen einen eigenen Bildschirm. Nichts
  verlässt diesen PC ([KI-Aktivität](docs/CONFIGURATION.md#ai-activity), englisch).
</details>

### Überall

<table>
<tr>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#several"><img src="docs/images/tile-panels.png" width="100%" alt="Drei Panels zugleich: eine 9,2-Zoll-Leiste mit Lumen, ihr Companion und ein 3,5-Zoll-Panel"></a><br>
<b>Mehrere Panels zugleich</b><br>
<sub>Bis zu vier, jedes mit eigenem Theme, in einem Takt; Companions zeigen, was das erste auslässt.</sub></td>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#sizes"><img src="docs/images/tile-vertical.png" width="100%" alt="Die Bildschirme von Libre Panel für eine Leiste, die hochkant steht, nebeneinander"></a><br>
<b>Jedes Panel</b><br>
<sub>Von 0,96 bis 12,3 Zoll, rund und hochkant: Jedes Theme legt sich neu aus.</sub></td>
</tr>
</table>

<details>
<summary><b>Mehr zu deinen Panels</b>: Companions, Szenen, das Panel als Monitor, der Player</summary>
<br>

- **Mehrere Panels.** Dieselben Messwerte im selben Takt; das Licht und die Übergänge laufen über sie
  wie über einen Bildschirm. Ein Panel neben Lumen bekommt **Lumen Companion**: jeden Kern, die
  Temperaturen mit drehenden Lüftern, die Laufwerke und die Prozesse, und Lumen lässt weg, was sein
  Companion zeigt. Ein Bild kann sich über alle Panels spannen, **Szenen** legen mit einem Klick auf
  jedes Panel ein Theme, und erreicht ein Sensor seine kritische Grenze, pulsiert der Rand jedes
  Panels rot. Die drei Lüfter-Displays eines JONSBO ZC-360 sind drei eigene Panels
  ([mehrere Panels zugleich](docs/CONFIGURATION.md#more-panels-at-once), englisch).
- **Jede Größe.** Die runden Panels bekommen Bildschirme, die für den Kreis angelegt sind, und auf
  einer hochkant montierten Leiste wird jeder Bildschirm neu angeordnet statt gedreht.
- **Das Panel als Monitor.** *Bildschirm* bringt einen deiner Monitore, einen Teil davon, ein Fenster
  oder einen eigenen Monitor, auf den der Desktop sich erweitert, auf ein Panel. Unter Windows (mit
  dem quelloffenen Virtual Display Driver, aus der App eingerichtet) und unter Linux mit X11 und
  Wayland. Ein TURZX-Panel im Videomodus bekommt ihn direkt als Videostrom.
- **Der Player** zeigt deine Videos, GIFs und Bilder auf einem Panel statt seines Themes: hineinziehen,
  eins anklicken, und die Bibliothek spielt von dort an, immer wieder oder gemischt, mit Pause,
  Weiter und Spulen. Beim Stoppen kommt das Theme zurück.
</details>

### Mach es zu deinem

<table>
<tr>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#conversation"><img src="docs/images/tile-in-conversation.png" width="100%" alt="Tube Radio, ein Theme, das ein KI-Assistent aus einem Satz gemacht hat: eine bernsteinfarbene Skala für den Prozessor und eine beleuchtete Leiste mit Zeigern"></a><br>
<b>Gestalten im Gespräch</b><br>
<sub>Sag deinem KI-Assistenten, wie das Panel aussehen soll; er macht das Theme.</sub></td>
<td width="50%" valign="top"><a href="https://syntensa.github.io/libre-panel/de/#start-screen"><img src="docs/images/tile-start-screen.png" width="100%" alt="Das Bootlogo des Panels: Zeichen und Name von Libre Panel"></a><br>
<b>Startbildschirm</b><br>
<sub>Das eigene Bootlogo und der Standby-Clip des Panels, im Look von Libre Panel.</sub></td>
</tr>
</table>

<details>
<summary><b>Mehr zu beidem</b>: welche Assistenten, und welche Panels einen Startbildschirm bekommen</summary>
<br>

- **Gestalten im Gespräch.** Sag dem KI-Assistenten, den du schon nutzt (Claude Code, Codex, Claude
  Desktop), wie dein Panel aussehen soll. Er macht das Theme, sieht sich das Bild an, verbessert es
  und zeigt es auf dem Panel; ein Klick in *Start → Themes* richtet das ein. Libre Panel enthält
  keine KI und sendet selbst nichts ([so geht es](docs/THEMES.md#design-with-your-ai-assistant),
  englisch).
- **Startbildschirm.** TURZX-USB-Panels zeigen beim Einschalten ein eigenes Logo und spielen beim
  Start des PCs einen Clip. Libre Panel zeichnet beides im Look deiner Wahl (dem eigenen, Polarlicht,
  Puls, Platine, Nacht, Pegel oder Dunkel), passend zur Größe deines Panels, und gibt dir die Dateien
  dazu.
- **Auf dem 9,2" und dem 12,3" spielt Libre Panel sie auf das Panel**, auf einen Klick unter
  *Einstellungen → Panel → Startbildschirm*: gemacht für einen Platz, der sicher da ist (höchstens
  480.000 Bytes auf dem 9,2", 650.000 auf dem 12,3"), das Panel wird davor und danach gefragt, was
  auf ihm liegt, und nichts wird gelöscht, um Platz zu schaffen. Genau das fehlte 0.9.1: Einem 9,2"
  ging der Platz aus, und es startet seitdem immer wieder neu. Pegel hat mehr Details, als fein in
  diesen Platz passen, und wird nicht geschrieben.
- **Das 8,8"** bekommt den Platz des 9,2"; auf **die anderen Panels der Familie**, deren Platz nicht
  bekannt ist, schreibt Libre Panel nur, wenn du es nach einer deutlichen Warnung auf eigenes Risiko
  ausprobierst, und bittet dich danach, das Ergebnis zu teilen. Was auf einem Panel liegt, lässt sich
  immer abfragen, und ein Bootlogo wieder entfernen: dann zeigt das Panel sein Werkslogo.
</details>

## Die App

<p><img src="docs/media/app-drag-module.gif" width="100%" alt="Gestalten: ein Wetter-Modul wird aus der Bibliothek auf ein 3,5-Zoll-Panel gezogen, breiter gemacht und zeigt beim Wachsen mehr"></p>

<table>
<tr>
<td width="50%" valign="top"><img src="docs/media/app-look.png" width="100%" alt="Look: ein Klick auf die Farbwelt Neon färbt ganz Lumen um, und ein Testhinweis zeigt, wie Hinweise aussehen werden"><br>
<b>Look</b>: acht Farbwelten und wie Ringe, Balken, Verläufe und Schrift gezeichnet werden: als
Licht, Facette, Acryl oder flach.</td>
<td width="50%" valign="top"><img src="docs/media/app-command-palette.png" width="100%" alt="Strg+K: die Eingabe neon findet den Look Neon zwischen Themes, Panels und Bausteinen, und Enter setzt ihn für das ganze Panel"><br>
<b>Strg+K</b> findet jeden Befehl, jedes Theme, Modul, jeden Sensor und jede Einstellung mit ein
paar Buchstaben.</td>
</tr>
</table>

- **Gestalten**: Bausteine aufs Panel ziehen. Ein Modul passt sich dem Platz an, den du ihm gibst,
  und zeigt umso mehr, je größer es ist; 35 davon, von jedem Kern über den Ping und einen Timer bis
  zum nächsten Termin.
- **Start** zeigt das Panel auf einen Blick, die Themes dafür und die der Community, die Karten und
  die Abfolge; **Zustand**, wie es läuft, und mit eingeschaltetem Gedächtnis den **Verlauf**:
  Temperaturen, Last und Leistung über einen Tag, eine Woche oder einen Monat, dazu die gespielten
  Spiele.
- **Einstellungen** schreibt die `config.toml` für dich, Kommentare bleiben stehen, und findet die
  Namen von Prozessor, Grafikkarte und Arbeitsspeicher selbst. **Tastenkürzel** halten das Panel an,
  ändern seine Helligkeit oder öffnen die App aus jedem Fenster.
- In einem eigenen Fenster, in zehn Sprachen: Deutsch, Englisch, Französisch, Spanisch, Italienisch,
  Polnisch, Portugiesisch (Brasilien), Russisch, Japanisch und vereinfachtes Chinesisch.

## Themes

<p align="center"><img src="docs/images/gallery.png" width="100%" alt="Die eigenen Themes von Libre Panel auf ihren Panels: Lumen und Studio auf 9,2-Zoll-Leisten, darunter Slate (5 Zoll), Libre Default (3,5 Zoll), Orbit (rund), Column (3,5 Zoll hochkant) und Pico (0,96 Zoll)"></p>

Jedes Theme passt auf jedes andere Panel und ordnet sich dafür neu an. Themes sind schlichtes
JSON mit ihren Bildern und Schriften und können keinen Code ausführen
([alle eingebauten Themes](docs/THEMES.md#every-built-in-theme), [das Theme-Format](docs/THEMES.md),
englisch).

<details>
<summary><b>Jedes Theme</b>, und wofür es gemacht ist</summary>
<br>

| Theme | Gemacht für | Was es zeigt |
|---|---|---|
| **Lumen** | 8,8"- und 9,2"-Leisten, dort der Standard | was läuft, die Uhrzeit mit der Last als Licht, leuchtende Ringe, benannt nach deiner Hardware |
| **Studio** | 8,8"- und 9,2"-Leisten | ruhig: eine große Uhr, das Kartenfach und leuchtende Ringe |
| **Encore** | 8,8"- und 9,2"-Leisten | für Musik: das Cover groß, seine Farben hinter dem ganzen Bildschirm |
| **Nimbus** | 8,8"- und 9,2"-Leisten | fürs Wetter: jetzt, die nächsten Stunden und Tage, der Mond |
| **Almanac** | 8,8"- und 9,2"-Leisten | eine Uhr mit dem Monat; **Almanac Analog** auf einem Zifferblatt |
| **Terra** | 8,8"- und 9,2"-Leisten, 12,3" | die Erde, wie sie gerade ist, und sie dreht sich: Tag und Nacht, die Lichter der Städte, dein Ort |
| **Arena** | 8,8"- und 9,2"-Leisten, 12,3" | für den Spielmodus: die FPS groß, CPU und GPU, jeder Kern |
| **Agents** | 8,8"- und 9,2"-Leisten, 12,3" | was Claude Code und Codex tun; **Agents Claude** für Claude Code allein |
| **Libre Default** | 3,5", der Standard auf allen anderen Panels | zwei leuchtende Ringe, ein scrollender Verlauf, eine Karte in der Ecke |
| **Slate** | 5" | vier Karten: CPU, GPU, Arbeitsspeicher und Netzwerk |
| **Orbit** | rund, 2,1" und 2,8" | drei Ringe um eine große Uhr |
| **Column** | 3,5" hochkant | die Uhr, eine Zeile je Ressource und das Netzwerk |
| **Pico** | 0,96" | CPU mit Temperatur, und Arbeitsspeicher |
| **Companions** | ein Panel neben dem ersten | Lumen, Arena, Encore und Almanac Companion: was das erste Panel weglässt |
| **High Contrast** | jede Größe von 2,1" bis 12,3" | Weiß auf Schwarz in sehr großen Ziffern, auch von weitem lesbar |

</details>

<details>
<summary><b>Alle 35 Module</b>: die Bausteine eigener Themes</summary>
<br>
<p align="center"><img src="docs/images/module-catalog.png" width="100%" alt="Jedes Modul auf zwei Zellen: Ring, große Zahl, Verlauf, Balken, Temperaturen, CPU-Kerne, Laufwerke, Prozesse, Netzwerk, Netzwerkdetails, Ping, Akku, Stromverbrauch, USV, Spiel-FPS, sehr große Zahl; Uhrzeit, Kalender, Analoguhr, Weltuhr, Countdown, Timer, Sonne und Mond, Mond, Wetter, die nächsten Tage; Musik, Lautstärke, Mikrofon, Termine, Dashboard, KI-Aktivität, Bild, System und Titel"></p>

Hardware bis zu jedem Kern, jedem Laufwerk und jedem Lüfter, der Strom, den der PC zieht, und was er
kostet, eine USV; Uhren für jede Zeitzone, Sonnenauf- und -untergang und der Mond (berechnet, ohne
Internet); was gerade läuft, deine Kalender (jede `.ics`), Werte aus Home Assistant, MQTT und JSON,
eine Diashow. Ein Modul tritt zur Seite, wenn seine Messwerte fehlen, und kostet nichts, solange
kein Theme es zeigt.
</details>

### Themes der Community

*Start → Themes → Themes der Community* zeigt, was andere gebaut haben, zuerst das für dein Panel;
**Installieren** legt eins zu deinen, und **Aktualisieren …** setzt eine neuere Version an seine
Stelle. *Mit allen teilen …* auf der Karte deines eigenen Themes öffnet das ausgefüllte Formular auf
GitHub: Eine Prüfung zeichnet sein Bild, und nach einem Blick darauf steht es in der App aller. Die
App holt die Themes nur aus diesem Repository, prüft jedes vor dem Entpacken gegen seinen SHA-256 und
verrät GitHub nichts über dich oder dein Panel
([Teilen, Schritt für Schritt](community/themes/README.md)).

## Unterstützte Panels

Finde deins nach Name, Größe, Anschluss oder USB-ID mit dem
[Panel-Finder](https://syntensa.github.io/libre-panel/de/#panels) auf der Website, oder in dieser Liste nach Hersteller.

<p>
  <picture>
    <source media="(max-width: 600px)" srcset="docs/images/panels-phone-de.png">
    <img src="docs/images/panels-de.png" width="100%" alt="Die Panels, die Libre Panel ansteuert, nach Hersteller, jeweils mit ihrem Anschluss: mit leuchtendem Punkt die auf echten Panels verifizierten, mit Ring die unterstützten, noch nicht verifizierten. Dasselbe folgt als Tabelle.">
  </picture>
</p>

<details>
<summary><b>Dasselbe als Tabelle</b>, zum Suchen und Kopieren</summary>
<br>

<!-- panel-lists: table (written by tools/panel_lists.py) -->

| Marke | Verifiziert auf echten Panels | Unterstützt, noch nicht verifiziert | Verbunden als |
|---|---|---|---|
| **Turing / TURZX** | 8,8", 9,2", 12,3" | 1,6", 2,1" rund, 2,8" rund, 4,6", 5,2", 8" | USB, Videomodus |
| **Turing Smart Screen** | 3,5", 8,8" | 2,1" rund, 5", 8" im Gehäuse Nox Hummer | COM-Port |
| **JONSBO** | ZC-360, jedes Display ein eigenes Panel; DS339, DS916, DS360, TX360 | ZC-360 als ein Bild, TF3-360SC | USB, COM-Port: DS916, DS360 |
| **Waveshare USB Monitor** | 2,8", als USB-Display | – | USB |
| **UsbPCMonitor** | – | 3,5", 5", 7" | COM-Port |
| **XuanFang** | – | 3,5" | COM-Port |
| **Kipye Qiye** | – | 3,5" | COM-Port |
| **WeAct Display FS V1** | 0,96" | 3,5" | COM-Port |
| **VMAX** | – | 4,6" | USB |
| **Hongtai / Jungle Leopard** | MAJESTY 9,16" (auch als Jungle Leopard / TZMRIT 9,16" verkauft) | Chill Arc 360, MSI EZ Display und mehr | COM-Port |
| **Lian Li** | Universal Screen 8,8" | Universal Screen 9,2", HydroShift II, OLED Curve | USB |
| **Thermalright** | Trofeo Vision 9,16" | Trofeo Vision 6,86", 11,3" | USB |
| **BeadaPanel** | – | jedes Modell | USB |
| **NZXT Kraken** | – | mit LCD | USB |
| **Thermaltake** | – | 6"-LCD | USB |
| **AIGO** | Gehäusedisplay des Xingcanchen, 9,16" | – | USB |
| **Valkyrie** | Kühlerdisplay des B360-GT VK, 3,95" | B360-GT VK mit MS9132-Chip, 3,95"; VK03 6,2" | USB |

**Noch nicht unterstützt:** GUITION 3,5", Fuldho 3,5", AX206-Bilderrahmen sowie TL LCD,
Galahad II LCD und Lancool 207 von Lian Li.

<!-- panel-lists: end -->

</details>

**Du hast ein unverifiziertes?** Der Panel-Test in der App (*Zustand → Diagnose*, oder
`libre-panel doctor`) prüft es von Anfang bis Ende und schreibt einen Bericht ohne
Seriennummern; ein Klick öffnet einen
[Panel-Bericht](https://github.com/syntensa/libre-panel/issues/new?template=panel_support.yml)
damit ausgefüllt, und das Modell gilt für alle als verifiziert. Die Panels am COM-Port sind die
ältere, langsamere Bauart, deshalb hält Libre Panel ihre Bewegung ruhig; den Videomodus gibt es
für die TURZX-USB-Panels. Jedes Modell mit seinen USB-IDs und seiner Einrichtung:
[docs/HARDWARE.md](docs/HARDWARE.md) (englisch).

## Installation

<table>
<tr>
<td width="33%" valign="top">
<b>Windows 10 und 11</b><br>
<sub>64 Bit</sub>
<br><br>
Das <b>Setup</b> installiert für alle Benutzer, mit Startmenü-Eintrag und, in Kästchen, die
sagen, was jedes ist, Start bei der Anmeldung und dem Sensordienst. Oder das <b>portable Zip</b>.
<br><br>
<a href="https://github.com/syntensa/libre-panel/releases/latest">Download</a>
</td>
<td width="33%" valign="top">
<b>Linux</b><br>
<sub>x86-64</sub>
<br><br>
Das <b>AppImage</b>: ausführbar machen und starten, ohne Installation. <i>Start</i> gibt
deinem Benutzer mit einem Klick USB-Zugriff aufs Panel. Oder der <b>Tarball</b>.
<br><br>
<a href="https://github.com/syntensa/libre-panel/releases/latest">Download</a>
</td>
<td width="33%" valign="top">
<b>Mit Python</b><br>
<sub>3.11 oder neuer</sub>
<br><br>
<b>pipx</b> installiert dieselbe App wie die Downloads, aus dem Wheel des Releases für
Windows oder Linux.
<br><br>
<a href="#mit-python">Die Befehle</a>
</td>
</tr>
</table>

**Für Arch Linux** gibt es im AUR ein von der Community gepflegtes Paket,
[libre-panel](https://aur.archlinux.org/packages/libre-panel).

**Für ein Handy oder Tablet mit Android** als Panel ist die App die `.apk` unter denselben
[Dateien](https://github.com/syntensa/libre-panel/releases/latest)
([wie](docs/ANDROID.md#installing-it), englisch). Es geht auch ohne sie:
[im Browser des Geräts](#neu-in-10-dein-handy-ist-ein-panel).

### Erster Start

1. **Hersteller-App beenden.** Sie hält das Panel für sich fest.
2. **Libre Panel starten**, mit angestecktem Panel oder
   [mit einem Handy](#neu-in-10-dein-handy-ist-ein-panel). Die Windows-Downloads sind noch nicht
   signiert: SmartScreen fragt einmal nach (*Weitere Informationen → Trotzdem ausführen*), und
   Microsoft Defender hat einen schon für einen Trojaner gehalten ([ein Fehlalarm, und wie du
   sichergehst](#faq)). Unter Linux bietet *Start* an, deinem Benutzer Zugriff auf das Panel
   zu geben ([was dabei geschieht](docs/CONFIGURATION.md#linux-sensors-and-panel-access)).
3. **Einen Look wählen.** *Start* fragt „Wie soll es aussehen?“ mit den Themes für das
   gefundene Panel: Lumen auf den Leisten (etwa den 8,8"- und 9,2"-Leisten) und den runden
   480×480-Panels, Libre Default auf den anderen.
4. **Einschalten, was du willst.** In den *Einstellungen*: Wetter und Ort, Videomodus, die
   Dienste (alle aus, bis du sie einschaltest). Das Tray-Symbol hat Theme, Helligkeit, Pause
   und *Mit dem System starten*.

Die App öffnet sich in einem eigenen Fenster (WebView2 unter Windows, WebKitGTK unter Linux,
sonst im Browser; [Einzelheiten](docs/BACKGROUND.md#the-apps-window)).

### Alles ist dabei

Sensoren, Lüfter, Grafikkarte, Bildraten in Spielen (Windows) und der Videomodus brauchen kein
weiteres Programm: Die Downloads bringen mit, was die Funktionen ausführen, ffmpeg und unter Windows
PresentMon und den Installer des PawnIO-Treibers. Den Rest richtet ein einziger Schritt ein und fragt
dabei einmal, unter Windows nach Administratorrechten, unter Linux nach deinem Passwort. Libre Panel
selbst läuft ohne Administratorrechte.

<details>
<summary><b>Was jeder Download einrichtet, und warum</b></summary>
<br>

| | Windows-Setup | Portables Zip | Linux (AppImage) |
|---|---|---|---|
| **Sensoren von Prozessor, Mainboard, Arbeitsspeicher und Laufwerken** | der Sensordienst und der PawnIO-Treiber, zwei angehakte Kästchen | *Alle Sensoren freischalten* auf Start und unter *Einstellungen → Sensoren* richtet dasselbe ein | Prozessor und NVMe-Laufwerke werden ohne Rechte gelesen; *Sensoren und Panel-Zugriff einrichten* lädt die Kerneltreiber für den Lüfterchip des Boards und für SATA-Laufwerke |
| **Leistung des Prozessors** | liest der Sensordienst | ebenso | ein Schalter in dieser Karte, aus, bis du ihn einschaltest |
| **Grafikkarte** | liest der Sensordienst | ebenso, nach *Alle Sensoren freischalten* | AMD, Intel und NVIDIA, ohne Rechte gelesen |
| **Bildraten in Spielen** | PresentMon steckt im Download, mit eigenem Kästchen (angehakt; abgewählt sagt das Setup vorher, was dann nicht geht); das dritte Kästchen der Sensoren nimmt dich in die Gruppe *Leistungsprotokollbenutzer* auf | PresentMon steckt im Download; *Alle Sensoren freischalten* nimmt dich auf | nur unter Windows |
| **Videos, Player, Panel als Monitor** | ffmpeg steckt im Download | ffmpeg steckt im Download | ffmpeg steckt im Download |
| **USB-Zugriff aufs Panel** | nichts zu tun | nichts zu tun | dieselbe Karte schreibt die udev-Regel |
| **Einstellungen** | in deinem eigenen Ordner | im Ordner `data` neben dem Programm: Sie ziehen mit um | in deinem eigenen Ordner |

- **Einmal gefragt, dann läuft es.** *Nur für mich installieren* geht weiterhin: Das Setup installiert
  dann ohne Administratorrechte und überlässt die Systemteile *Alle Sensoren freischalten*. Die Werte
  kommen in wenigen Sekunden; Bildraten in Spielen zählen ab deiner nächsten Anmeldung, wenn Windows
  die neue Gruppenmitgliedschaft übernimmt.
- **Nur lesend.** Der Sensordienst regelt keinen Lüfter und ändert keine Einstellung der Hardware. Wer
  am PC angemeldet ist, kann seine Werte lesen; Netzwerk-Anmeldungen und andere Computer werden
  abgewiesen ([wie er gebaut ist](docs/BACKGROUND.md#the-sensor-service), englisch). *Entfernen* unter
  *Einstellungen → Sensoren*, die Deinstallation und unter Linux *Wieder entfernen* nehmen alles
  zurück. Bei jedem Release installiert der Build das Windows-Setup auf einem Testrechner, prüft, dass
  Libre Panel durch den Dienst liest, und deinstalliert es wieder; das Setup des AppImage läuft als
  Probelauf in der schmalen Umgebung, die `pkexec` ihm mitgibt.
- **Der Videomodus** braucht kein ffmpeg: Die Engine von Libre Panel kodiert ihn. Er schaltet
  sich auf dem 9,2" und dem 12,3" von selbst ein, sobald der Standby-Clip des Panels benannt
  ist; *Start* fragt einmal danach ([was er braucht](#faq)).
- **Die Programme** sind genau die Dateien, die ihre Projekte veröffentlichen, jede beim Bau des
  Downloads gegen eine SHA-256-Prüfsumme geprüft
  ([welche Programme](docs/CONFIGURATION.md#programs-that-come-with-the-downloads); ihre Lizenzen
  und Quellen stehen in [NOTICE.md](NOTICE.md)).
</details>

### Mit Python

```bash
pipx install "libre-panel @ https://github.com/syntensa/libre-panel/releases/download/v1.0.0/libre_panel-1.0.0-py3-none-manylinux_2_35_x86_64.whl"    # Linux
pipx install "libre-panel @ https://github.com/syntensa/libre-panel/releases/download/v1.0.0/libre_panel-1.0.0-py3-none-win_amd64.whl"    # Windows
libre-panel tray                    # die Hintergrund-App mit Tray-Symbol; öffnet ihr Fenster
libre-panel autostart enable        # bei jeder Anmeldung starten
```

<details>
<summary>Weitere Befehle</summary>

```bash
libre-panel                         # Panel und App im Terminal (Strg+C beendet)
libre-panel editor                  # nur der Server der App, ohne Panel (gibt seine Adresse aus)
libre-panel run                     # nur das Panel ansteuern
libre-panel preview lumen -o lumen.png    # ein Theme als Bild rendern
libre-panel models                  # alle bekannten Panels mit Auflösung
libre-panel devices                 # welches Panel ist angeschlossen?
libre-panel doctor                  # das Panel von Anfang bis Ende prüfen, Bericht schreiben
libre-panel sensors                 # jeder Sensor-Schlüssel mit seinem aktuellen Wert
libre-panel config init             # eine kommentierte config.toml schreiben
libre-panel location "Berlin"       # Koordinaten für das Wetter
libre-panel system-setup --linux    # Linux: ein Schritt für Panel-Zugriff und Mainboard-Lüfter
libre-panel udev-rules              # Linux: die Regel, die deinem Benutzer USB-Zugriff gibt
libre-panel quit                    # die Hintergrund-App beenden
```

</details>

## Datenschutz

**Nichts verlässt deinen PC, was du nicht selbst eingeschaltet hast.** Kein Konto, keine
Telemetrie. Die App wird nur für deinen eigenen PC ausgeliefert (127.0.0.1), und nur an
Anfragen mit einem geheimen Token, der bei jedem Start neu ist.

<details>
<summary><b>Was wohin geht</b>, Punkt für Punkt</summary>
<br>

- **Das Wetter** ist aus, bis du einen Ort setzt. Dann gehen nur seine Koordinaten an
  [Open-Meteo](https://open-meteo.com), alle 15 Minuten, oder, wenn du es mit eigenem
  Schlüssel wählst, die Koordinaten und der Schlüssel an
  [OpenWeatherMap](https://openweathermap.org). Einen Ort, den du per Name suchst,
  bekommt die Ortssuche von Open-Meteo erst, wenn du auf *Suchen* drückst; gespeichert wird
  er auf etwa einen Kilometer genau.
- **Neue Versionen**: *Start* fragt einmal, ob nachgesehen werden soll. Sagst du ja, fragt
  Libre Panel einmal am Tag bei GitHub nach der neuesten Version; die Anfrage trägt nur deine
  Versionsnummer, nichts über dich oder dein Panel. *Einstellungen → Start und System* schaltet
  es wieder aus.
- **Hinweise von anderen Programmen** sind aus, bis du sie erlaubst, und kommen dann nur von
  diesem PC und nur mit dem Schlüssel, den Libre Panel dafür erstellt hat.
- **Was du selbst anbindest**, spricht mit der Adresse, die du ihm gibst: Kalender (`.ics`),
  Home Assistant, MQTT, eine JSON-Adresse, der upsd einer USV. Der Ping verbindet sich mit
  1.1.1.1 (oder den Hosts, die du einstellst), solange ein Theme ihn zeigt, und ein Cover, das ein
  Player per Webadresse nennt, wird von dort geladen.
- **Messwerte an MQTT / Home Assistant** sind aus, bis du sie einschaltest. Dann gehen
  Temperaturen, Auslastung und Lüfter dieses PCs und die Bildrate des Spiels an deinen eigenen
  Broker, unter dem Namen des Computers; kein Titel, kein Spiel und keine Adresse, außer du
  fügst sie hinzu ([was genau](docs/CONFIGURATION.md#readings-to-mqtt-and-home-assistant)).
- **Handys und Tablets als Panels** sind aus, bis du eines koppelst. Dann steht ihre Seite jedem
  Gerät in deinem Heimnetz offen, und was ein Panel zeigt, auch Musiktitel, geht unverschlüsselt
  an das gekoppelte Gerät und an kein anderes; ins Internet geht davon nichts. Ein Handy kann nur
  zusehen und nichts ändern
  ([was genau](docs/CONFIGURATION.md#a-phone-or-tablet-as-a-panel)).
- **Ein KI-Assistent**, der Themes gestaltet, startet die Werkzeuge von Libre Panel als Programm
  auf diesem PC; was er dort liest, geht an seinen Hersteller wie alles, was du ihm sagst: das
  Panel, deine Themes und ihre Bilder mit erfundenen Messwerten
  ([was genau](docs/THEMES.md#design-with-your-ai-assistant)).
- **Die optionalen Dienste** behalten, was sie lernen, auf diesem PC: Gedächtnis und
  Rundenbericht in einer SQLite-Datei, die du öffnen oder löschen kannst; die Kühlungsanalyse
  liest die Konfiguration von FanControl und schreibt sie nie. Kein Titel, kein Fenstertitel
  und kein Dateiname wird gelesen.
- **Die KI-Aktivität** ist aus, bis du sie einschaltest und Claude Code oder Codex einrichtest.
  Ihre Hooks geben, was sie tun, nur an Libre Panel auf diesem PC weiter, mit einem eigenen
  Schlüssel; für die Nutzung des Abos fragt Libre Panel die Programme, die mit deiner Anmeldung
  bei ihren eigenen Servern nachfragen.
- **Die Namen deiner Hardware** landen nie im Log, und `libre-panel doctor` schreibt keine
  Seriennummern und keine persönlichen Pfade in seinen Bericht.
</details>

## Der Weg zu 1.0

<p><img src="docs/images/one.png" width="100%" alt="1.0, gezeichnet als Licht in gefrästen Rillen, die Null ein Ring, der sich gerade geschlossen hat. Darunter eine Linie mit einem Lichtpunkt für jeden Tag, der eine neue Version brachte, von 0.1.0 am 2026-10-01 bis 1.0 am 2026-12-24"></p>

Es waren zwölf Wochen und 48 Versionen; jeder Tag, der eine brachte, ist ein Punkt auf der Linie. Vor
ihnen allen gab es SPUR II, ein privates Dashboard für ein 9,2"-Panel an einem PC, das das
USB-Protokoll des Panels und seinen Videomodus auf echter Hardware erprobt hat. Seine Ideen (Licht in
gefrästen Rillen, die Karten, das Band, die Röhre) gehören jetzt Libre Panel, für jedes Panel und
jeden PC ([was daraus übernommen wurde](docs/SPUR2_MIGRATION.md), englisch).

**Danke** an alle, die es auf ihrem eigenen Panel ausprobiert und geschrieben haben, wie es lief. Dass
ein Modell in der Tabelle der Panels *verifiziert* ist, verdankt es meist den Leuten, denen es
gehört: Sie haben den Panel-Test laufen lassen, mitgeschnitten, wie das Programm des Herstellers mit
dem Panel spricht, oder eine Korrektur ausprobiert und gesagt, dass sie noch keine ist.

<details>
<summary><b>Schritt für Schritt</b>, von 0.1.0 an</summary>
<br>

| Version | Tag in 2026 | Was sie brachte |
|---|---|---|
| **0.1.0** | 1. Oktober | die erste: die TURZX-USB-Panels, ein Editor und fünf Themes |
| **0.2 bis 0.4** | 7. und 8. Oktober | die seriellen Panels und Module, die auf einem Raster einrasten |
| **0.5** | 12. Oktober | Lumen, Werte als Licht in gefrästen Rillen, und eine eigene App |
| **0.7** | 22. Oktober | bis zu vier Panels zugleich |
| **0.9** | 14. November | [in Rust neu geschrieben](#in-rust-neu-geschrieben) |
| **0.9.5** | 24. November | ein Licht und Übergänge über alle Panels |
| **1.0** | 24. Dezember | [dein Handy ist ein Panel](#neu-in-10-dein-handy-ist-ein-panel) |

</details>

### In Rust neu geschrieben

> *„Schreib's doch einfach in Rust neu!“* – der älteste Witz des Internets. Nur ist es keiner
> mehr: Seit 0.9 ist **Libre Panel in Rust geschrieben**.

Das Zeichnen, die Treiber aller 61 Panel-Modelle, die Sensoren, die Dienste, der Server der App, ihr
Fenster und Tray: rund 200.000 Zeilen Rust. Das Panel zeigt dieselben Bilder, Pixel für Pixel; der PC
braucht dafür bis zu 38&nbsp;% weniger Prozessor und rund ein Drittel weniger Speicher.

<details>
<summary><b>Gemessen</b>, auf dem 12,3" mit 25 Bildern pro Sekunde</summary>
<br>

| 12,3", 25 fps | 0.8.0 | 0.9.0 | Gespart |
|---|---|---|---|
| Lumen | 32–36 % CPU, 145–156 MB | **21–23 % CPU, 104 MB** | 34 % CPU, 30 % RAM |
| Arena | 37–38 % CPU, 147–150 MB | **30–33 % CPU, 99 MB** | 17 % CPU, 34 % RAM |
| Encore | 12 % CPU, 134 MB | **7 % CPU, 92–94 MB** | 38 % CPU, 31 % RAM |

App und Engine von Libre Panel zusammen, durch die Engine bis zum Panel: Prozessor in % eines Kerns,
privater Speicher; die Demo-Werte, je eine Minute, abwechselnd auf demselben Linux-Rechner. Das erste
Bild steht 0,4 bis 1,0 s nach dem Start auf dem Panel statt nach 0,7 bis 2,0 s.

Bis 0.9.4 war die Python-App die Referenz, und jedes eingebaute Theme, stehend und bewegt, stimmte
Pixel für Pixel mit ihr überein. Seitdem prüfen die Vergleichstests jede Änderung gegen die
festgehaltenen Antworten, und die ändern sich nur dort, wo eine Änderung gewollt ist.
</details>

## FAQ

<details>
<summary><b>Welches Panel habe ich?</b></summary>
<br>

Produktname und Aufkleber auf der Rückseite sagen es meist. Angesteckt listet `libre-panel devices`,
was es sieht: ein TURZX-USB-Panel mit der USB-ID `1cbe:…` und seiner Größe, die anderen als virtuellen
COM-Port (`COM3`, `/dev/ttyACM0`). *Start* nennt das gefundene Panel, unter *Anderes Panel* wählst du
selbst; im Zweifel fragt und prüft `libre-panel doctor`. Die [Hardware-Liste](docs/HARDWARE.md) kennt
jedes Modell.

Deins wird nicht gefunden? *Zustand → Diagnose → Mein Panel wird nicht gefunden* (oder `libre-panel
devices --report`) sagt, was das Projekt wissen muss, um
[es aufzunehmen](docs/HARDWARE.md#my-panel-is-not-in-the-list). Noch besser:
[ein USB-Mitschnitt des Herstellerprogramms](https://syntensa.github.io/libre-panel/de/capture/),
gelesen in deinem Browser.
</details>

<details>
<summary><b>Mein Handy erreicht den PC nicht. Was nun?</b></summary>
<br>

Beide müssen im selben Netz sein: Ein Gast-WLAN hält Geräte oft voneinander fern, und ein Handy mit
eingeschalteten mobilen Daten sucht den PC vielleicht dort draußen. Eine Firewall muss den Port
hereinlassen; Windows fragt beim ersten Mal danach. Hat sich die Adresse des PCs geändert, gibt ihm
*Neu verbinden* neben dem Gerät einen neuen Code, Theme und Einstellungen bleiben. Jeden Fall, und wie
der Bildschirm anbleibt, erklärt die
[Anleitung](docs/CONFIGURATION.md#a-phone-or-tablet-as-a-panel) (englisch). Das Gerät zeigt nur an: Es
nimmt keine Berührung an und hat keinen Ton.
</details>

<details>
<summary><b>Warum zeigen CPU-Temperatur und -Leistung unter Windows „--“?</b></summary>
<br>

Temperatur, Leistung und Takt des Prozessors, die Temperaturen von RAM und Laufwerken und die
Mainboard-Lüfter brauchen Administratorrechte und den Treiber **PawnIO**. Der **Sensordienst** von
Libre Panel hat sie, damit Libre Panel selbst sie nicht braucht
([wie das sicher bleibt](docs/BACKGROUND.md#the-sensor-service)); er liest mit der Bibliothek von
LibreHardwareMonitor, die in den Downloads steckt. „--“ steht nur dort, wo dieser Teil nicht
eingerichtet wurde: nach *Nur für mich installieren* oder beim portablen Zip. *Alle Sensoren
freischalten* auf Start oder unter *Einstellungen → Sensoren* richtet ihn mit einer Frage von Windows
ein. Mit pip: `libre-panel system-setup --service --pawnio` in einem als Administrator geöffneten
Terminal, oder ein LibreHardwareMonitor, den du selbst mit Webserver laufen lässt
([Einzelheiten](docs/CONFIGURATION.md#windows-sensors-gpu-power-fans)).
</details>

<details>
<summary><b>Warum fehlen unter Linux die Lüfter oder die CPU-Leistung?</b></summary>
<br>

Drei Dinge brauchen Rechte: die **USB-Berechtigung für das Panel**, der **Treiber für den Chip, der
die Mainboard-Lüfter liest** (der Kernel hat ihn, aber niemand lädt ihn), und, nur wenn du sie willst,
die **Leistung des Prozessors** (diese Zähler hält der Kernel seit 2020 von allen außer root fern).
*Start* zeigt eine Karte, wenn eines davon fehlt, und *Einstellungen → Sensoren* hat sie immer: ein
Klick, dein System fragt einmal nach dem Passwort, und die Karte sagt genau, was geändert wird. In
einem Terminal: `libre-panel system-setup --linux` (mit `--rapl` für die Leistung, mit `--remove` wird
alles zurückgenommen). Ein Board, für dessen Lüfterchip der Kernel keinen Treiber hat (manche MSI- und
Gigabyte-Boards), braucht einen von außerhalb des Kernels, den Libre Panel nicht installiert
([mehr](docs/CONFIGURATION.md#linux-sensors-and-panel-access)).
</details>

<details>
<summary><b>Wie bekomme ich den flüssigen Videomodus? Brauche ich ffmpeg?</b></summary>
<br>

Den Videomodus gibt es für die TURZX-USB-Panels, die einen Videodecoder haben. Gib unter
*Einstellungen → Panel* den Namen des Standby-Clips des Panels an, so wie ihn die Hersteller-App zeigt:
Auf dem 9,2" und dem 12,3" schaltet er sich dann von selbst ein; auf den anderen TURZX-USB-Panels
stellst du ihn zum Ausprobieren auf *an*. Er speichert nichts auf dem Panel. Die seriellen Panels
bekommen Standbilder, von denen nur die geänderten Teile gesendet werden
([Einzelheiten](docs/CONFIGURATION.md#video)).

[ffmpeg](https://ffmpeg.org) braucht er nicht: Das ist für Videos in Themes, den Player, das Panel als
Monitor und den Standby-Clip da. Die Downloads bringen es mit; mit einer Python-Installation
installierst du es selbst (Windows: `winget install ffmpeg`; Linux: das Paket deiner Distribution) oder
nennst es an derselben Stelle.
</details>

<details>
<summary><b>Brauche ich LibreHardwareMonitor, FanControl oder PresentMon?</b></summary>
<br>

Nein: Die Bibliothek von LibreHardwareMonitor und Intels
[PresentMon](https://github.com/GameTechDev/PresentMon) stecken in den Windows-Downloads. PresentMon
zählt die Bilder eines Spiels, solange ein Theme sie zeigt; dafür braucht es dein Konto in der
Windows-Gruppe „Leistungsprotokollbenutzer“ („Performance Log Users“). Das dritte Kästchen des Setups
(oder *Alle Sensoren freischalten*) nimmt dich auf, ab der nächsten Anmeldung
([wie](docs/CONFIGURATION.md#more-sensor-sources)). Wo RivaTuner Statistics Server ohnehin läuft, können
die Bildraten stattdessen von dort kommen. Die Kühlungsanalyse liest die Lüfterkurven von FanControl,
falls du FanControl nutzt.
</details>

<details>
<summary><b>Windows Defender meldet einen Trojaner. Stimmt das?</b></summary>
<br>

Nein, das ist ein Fehlalarm. Ein Fund, dessen Name auf `!ml` endet, wie
`Trojan:Win32/Bearfoos.A!ml`, ist eine Vermutung von Defenders maschinellem Lernen, kein Treffer
bekannter Schadsoftware, und solche Vermutungen treffen neue Programme ohne Signatur, wie es die
von Libre Panel noch sind. So gehst du sicher, dass deine Datei die hier gebaute ist:

- **Ihre SHA-256** ist die in `SHA256SUMS` auf der Seite des Releases. In der PowerShell:
  `Get-FileHash .\libre-panel-0.9.4-windows-x64-setup.exe` (Linux: `sha256sum -c SHA256SUMS`).
- **Wo sie gebaut wurde:** Ab 0.8.0 bestätigt GitHub mit seiner Signatur für jeden Download,
  dass der Release-Workflow dieses Repositorys ihn gebaut hat, und aus welchem Commit:
  `gh attestation verify libre-panel-0.9.4-windows-x64-setup.exe --repo syntensa/libre-panel`.

Wenn sie es ist, erlaube sie unter *Windows-Sicherheit → Viren- & Bedrohungsschutz →
Schutzverlauf* (*Aktionen → Auf Gerät zulassen*), starte das Setup noch einmal und melde die
Datei Microsoft als Fehlalarm
([Datei einreichen](https://www.microsoft.com/en-us/wdsi/filesubmission), *Incorrectly detected
as malware/malicious*). Wenn nicht, stammt sie nicht von hier: Lösche sie und lade Libre Panel
nur von seinen [Releases](https://github.com/syntensa/libre-panel/releases). Ab 0.8.0 sagen die
Programme auch, wer sie gemacht hat, und ab 0.9.0 sind sie aus Libre Panels eigenem Rust-Code
kompiliert, ohne den Lader von PyInstaller, den viele Programme teilen; das Signieren der
Downloads ist geplant.
</details>

<details>
<summary><b>Kann es meinem Panel schaden?</b></summary>
<br>

Für Themes sendet Libre Panel nur Anzeigebefehle: Bilder, Helligkeit, Video. Die Firmware fasst es nie
an; Updates dafür bleiben Sache der Hersteller-App. Das Einzige, was es je auf einem Panel speichert,
ist ein Startbildschirm, auf einen Klick, und das hat einmal geschadet: Ein 9,2"-Panel startet immer
wieder neu, seit sein Startbildschirm mit 0.9.1 geschrieben wurde, das eine Datei auf ein Panel zwang,
auf dem kein Platz mehr war. Seit 0.9.4 schreibt Libre Panel nur Dateien für einen Platz, der sicher da
ist, auf anderen Modellen nur, wo du zustimmst, es zu versuchen, und prüft jedes Schreiben davor und
danach ([mehr](docs/CONFIGURATION.md#the-panels-start-screen)).
</details>

<details>
<summary><b>macOS?</b></summary>
<br>

Seit 0.5 nicht mehr: Unterstützt werden Windows und Linux, und die macOS-Builds früherer
Versionen hat niemand heruntergeladen.
</details>

## Dokumentation

Die Dokumentation ist englisch.

| Thema | Was drinsteht |
|---|---|
| [Panels](docs/HARDWARE.md) | jedes Modell, seine USB-IDs, die Einrichtung je System und wie du deins hinzufügst |
| [Konfiguration](docs/CONFIGURATION.md) | jede Einstellung der `config.toml`: Sensoren, Dienste, Video, Sprachen |
| [Hintergrund-App](docs/BACKGROUND.md) | das Tray, der Autostart, das Fenster der App und der Sensordienst |
| [Themes](docs/THEMES.md) | das Theme-Format, die Module und jeder Sensor-Schlüssel |
| [Plugins](docs/PLUGINS.md) | eigene Sensoren, Dienste und Treiber |
| [Architektur](docs/ARCHITECTURE.md) | wie es gebaut ist, von den Messwerten bis zum Panel |
| [Protokolle](docs/protocol/turzx-usb.md) | das TURZX-USB-Protokoll und die [seriellen](docs/protocol/serial.md) |
| [Roadmap](docs/ROADMAP.md) · [Changelog](CHANGELOG.md) | was kommt, und was kam |

## Mitmachen

Am meisten hilft gerade ein **Panel-Bericht**: `libre-panel doctor` auf einem Modell, das als
*unverifiziert* gilt, macht es für alle *verifiziert*. Themes sind in der
[Galerie der Community](community/themes/README.md) und in den
[Discussions](https://github.com/syntensa/libre-panel/discussions) willkommen; eine Sprache
braucht eine JSON-Datei ([wie](docs/CONFIGURATION.md#language)); Code, Treiber und Plugins
beginnen bei [CONTRIBUTING.md](CONTRIBUTING.md). Sicherheitslücken bitte über ein
[privates Advisory](SECURITY.md) melden.

## Lizenz und Hinweise

Libre Panel ist freie Software unter der [GPL-3.0-or-later](LICENSE). Die eingebauten Themes
haben ihre eigene Lizenz, angegeben in jeder `theme.json`. Es steht auf den Schultern von
[turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python)
(GPL-3.0), dessen Reverse Engineering diese Panels dokumentiert; die Windows-Downloads bringen
[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) mit
(MPL-2.0), [PresentMon](https://github.com/GameTechDev/PresentMon) (MIT) und den Installer des
Treibers [PawnIO](https://pawnio.eu) (GPL-2.0-or-later mit Ausnahme), und jeder Download
[ffmpeg](https://ffmpeg.org) (GPL-3.0-or-later); die Schriften sind Barlow, JetBrains Mono und
Liberation Sans (SIL OFL 1.1); Wetterdaten von [Open-Meteo.com](https://open-meteo.com) (CC BY 4.0). Alles in
[NOTICE.md](NOTICE.md).

„TURZX“, „Turing Smart Screen“ und andere Produktnamen sind Marken ihrer Inhaber. Libre Panel
ist ein unabhängiges Projekt und mit ihnen nicht verbunden.
