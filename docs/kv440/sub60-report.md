# Crimson bei 500.000 Eingabetokens

Stand vom 18. Dezember 2026 auf feat/context, Basis 443de12a2230eb3bf35d6d7fccb0fdb5ab6e6633 mit lokalen Änderungen. Die Messung läuft auf der RX 7900 XTX mit RADV Mesa 26.3.1-arch1.3, Qwen4-35B-A3B UD-IQ4_XS, Q8-KV und Spekulationstiefe 2. Die Karte bleibt auf auto. Der Endpunkt hat einen Textslot, 524.288 Kontextpositionen und einen 90.112er-Ring. Die Gewichte der ersten acht Expertenschichten liegen bei beiden Varianten im Hostspeicher. Die frühere Platzierung aller Gewichte auf der Karte überschreitet das verfügbare Budget mit Desktopreserve. Die historischen 102 Sekunden haben deshalb ein anderes Speicherprofil.

## Zeit bis zum ersten sichtbaren Inhalt

Jede gewertete Anfrage verarbeitet 499.999 neue Positionen im Prefill. Das letzte Eingabetoken gehört zum ersten Decode-Schritt. Kein Treffer im Präfixcache. Der Client misst vom POST bis zum ersten sichtbaren Text. Das Modell ist vorgeladen. Alle Zeiten in der Tabelle sind Sekunden. Jede Zelle basiert auf zehn gültigen Einzelmessungen.

| Aufgabe | Seiten | Minimum | Median | Maximum | MAD | Median Prefill | Unter 60 s |
|---|---:|---:|---:|---:|---:|---:|---:|
| RF | 280 | 111,011 | 112,003579 | 112,627 | 0,108 | 111,697 | 0/10 |
| RF | 440 | 110,304 | 111,094898 | 112,223 | 0,082 | 110,766 | 0/10 |
| Code | 280 | 109,715 | 111,140190 | 112,217 | 0,288 | 110,978 | 0/10 |
| Code | 440 | 109,194 | 110,526102 | 111,692 | 0,723 | 110,366 | 0/10 |

Die Auswertung in pairs.csv verwendet Nanosekunden. Für die Referenz fehlen 52,003579 s bei RF und 51,140190 s bei Code bis zur Grenze. Mit dem Restaufwand des jeweiligen Laufs muss die Prefill-Rate im Median über 8.376,53 bzw. 8.355,66 Positionen/s liegen. Der strikte Test erfolgt je Aufgabe am ungerundeten Median. Ladezeiten der Referenz lagen im Median bei 3,68 bzw. 3,78 s.

## Entscheidung zum Seitenlayout

Die paarweise Differenz 440 minus 280 betrug im Median −0,767757 s bei RF und −0,533336 s bei Code. In beiden Serien gewann 440 sieben von zehn Paaren. Die in selection.md festgelegte Regel verlangt mindestens acht Siege in jeder Serie. Bei Code blieb die Differenz zudem innerhalb der größeren Streuung von 0,723089 s. Der Vergleich behält 280 als Referenz. Beide Arme liefen mit demselben Serverbinary af0ae3e396746165cff261fb55815f58786cac22c3173c27cbf21aa13b8866f0.

Die Blockwerte zeigen, weshalb die zweite Messreihe nötig war. Die Differenz ist 440 minus 280. Der Prozentwert verwendet in jedem Paar 280 als Nenner. Die Schwelle ist die größere der beiden Einzel-MADs.

| Aufgabe und Block | Siege 440 | Differenz in ms | Gewinn in % | MAD der Differenzen in ms | Schwelle in ms |
|---|---:|---:|---:|---:|---:|
| RF 1 | 4/5 | −1.099,600 | 0,981 | 551,393 | 127,470 |
| RF 2 | 3/5 | −534,769 | 0,477 | 474,994 | 89,401 |
| RF gesamt | 7/10 | −767,757 | 0,685 | 526,464 | 108,436 |
| Code 1 | 2/5 | +113,772 | −0,104 | 442,079 | 1.081,166 |
| Code 2 | 5/5 | −679,566 | 0,612 | 134,058 | 695,239 |
| Code gesamt | 7/10 | −533,336 | 0,482 | 365,740 | 723,089 |

Beide Layouts belegen dieselbe Allokation. Die zusätzliche Nutzung des ausgeliehenen Ringbereichs reduziert die geplante Historie um 20.878.458.880 Byte. Die Korrektheitsprüfung im tiefen Fenster über die Schichten 36 bis 39 ergab identische geordnete Block-IDs, KV-Zellen, Residuen und Projektionen. Der Replay mit vorab geladener Historie brauchte 164,550 ms, die vollständigen seriellen Varianten 182,394 ms mit 280 und 181,350 ms mit 440 Seiten. Das Vorladen dient nur als lokale Gegenprobe.

## Betrieb und Antwortqualität

In den 40 gewerteten Endpunktläufen betrug der niedrigste beobachtete freie VRAM 3.992,26 MiB. Zusätzlich zum vorhandenen Verbrauch reserviert die Prüfung 3.072 MiB und 64 MiB Sicherheitspuffer. Der kleinste verfügbare Hostspeicher in dieser Serie betrug 39.579,41 MiB. Kein gewerteter Server verwendete Swap. Der Prozess konnte die N-Gramm-Tabelle mit dem bestehenden Speicherlimit nicht sperren. Die Systemlimits blieben unverändert. Ausgeschlossene Versuche mit Swap-Druck oder einer Treiberwarnung sind im lokalen Versuchsprotokoll enthalten. Ein betroffenes Messpaar wurde jeweils vollständig wiederholt.

Bei fünf der 40 Läufe stieg der systemweite Swap-out-Zähler vorübergehend. Der höchste Wert über zehn Sekunden war 98,62 MiB. Die vorab festgelegten Abbruchgrenzen standen bei mehr als 128 MiB innerhalb von zehn Sekunden, sechs aufeinanderfolgenden Anstiegen oder jeglichem Swap des Servers. Für eine zusätzliche Auswertung ohne jeden systemweiten Anstieg entfallen vollständig die RF-Paare 2, 3, 6 und 9 sowie das Code-Paar 10. Bei RF bleiben 3/6 Siege mit −0,201 s, bei Code 6/9 mit −0,521 s. Insbesondere das Ergebnis für RF ist empfindlich gegenüber der Systemlast. Die Auswahl von 280 bleibt bestehen.

Die zehn Abbrüche in interruptions.csv ließen die folgende kalte Anfrage unverändert. Die späten Abbrüche warteten 2,137 und 2,203 s auf den Abschluss des laufenden Batches einschließlich Handoff und Idle-Prüfung. Das Signal beim Aufzeichnen der Spiegelung beweist keinen zeitgleichen physischen DMA-Transfer. Warme Fortsetzungen trafen 98.599 Positionen und zeigten nach 308 bzw. 393 ms Inhalt. Der Test mit vier Varianten verglich 1.315.556.928 Snapshot-Bytes und 3.831.371 32-Bit-Werte einschließlich erzwungener Folgeschritte nach Rücksprüngen auf 92.160, 90.112, 88.064 und 51.200.

Die Antworten, erzeugten Tokenfolgen und MTP-Runden entsprachen dem archivierten Vergleich. Nach den ersten drei Runden lag der Median der Zeit je bestätigtem Folgetoken bei 5,94 ms für RF und 9,09 ms für Code mit 280 Seiten. Mit 440 Seiten waren es 5,94 und 8,95 ms. Die Antworten sind mit 41 bzw. 68 Tokens kurz. In beiden Layouts wurden bei RF 27 von 28 und bei Code 41 von 53 Drafts akzeptiert. Der RF-Faktentest bleibt bei 3/5. Für alder kam die alte ID 166172 anstelle von 240891, für cedar 223646 anstelle von 988598. Das blockiert die Qualitätsfreigabe.

## Zeitbilanz vor den Kernelversuchen

Der zweite Profiling-Build e35f352f24f68bed58e58233c6ee3b2653c5d03f663c38538e9f53898a591831 erreichte ohne Marker 112,169 s bei RF und 110,885 s bei Code. Die Abweichung vom jeweiligen Referenzmedian betrug +0,147 % und −0,229 %. In den ersten Kurztests hatte die alte RF-Konfiguration das 8.192er-Batching abgeschaltet. Die Planprüfung stoppte diesen Versuch vor dem Laden. Der neue Build behält den Batch bei explizitem Sweep-Profiling bei.

Die folgende Bilanz verwendet je einen kalten Gruppenlauf. Die Zeiten sind in Sekunden angegeben. Alle GPU-Intervalle liegen auf derselben seriellen Queue. Die Hostwartezeit überschneidet sich mit der GPU-Ausführung. Sie geht kein zweites Mal in die Summe ein. Der Rest enthält unter anderem Hostvorbereitung, Lücken zwischen Submissions, Ausgabe und nicht markierte GPU-Arbeit. Gruppen messen Zeit zwischen Markierungen einschließlich möglicher Abhängigkeiten zum Vorgänger.

| Bereich | RF | Code |
|---|---:|---:|
| Experten einschließlich gemeinsamem Experten und Routing | 30,462 | 30,308 |
| GDN einschließlich Projektionen | 26,946 | 26,934 |
| Sparse Attention einschließlich Vorbereitung und Projektionen | 22,523 | 22,552 |
| Mixer, PLE, Checkpoints, MTP und sonstige GPU-Arbeit | 13,198 | 12,943 |
| Indexer, Top-k und Vereinigung | 12,328 | 12,297 |
| KV einschließlich Indexerverschiebung und Ring | 5,434 | 5,464 |
| Zeitlich nicht zugeordnet | 1,834 | 1,646 |
| Sichtbare Zeit im Gruppenlauf | 112,724 | 112,143 |

Die folgenden Teilzeiten aus groups.csv sind in den Summen oben enthalten. Die Messgrenzen trennen die Aufrufe im Befehlsstrom. Bei GDN bleibt die Summe aus Projektion und Faltung wesentlich stabiler als die beiden Einzelwerte.

| Teilbereich | RF in s | Code in s |
|---|---:|---:|
| MoE Routing, Sortieren und Gather | 3,048 | 3,022 |
| MoE Gate/Up | 16,397 | 16,279 |
| MoE Down | 8,040 | 8,116 |
| MoE Zusammenführung | 2,065 | 1,974 |
| Gemeinsamer Experte | 0,759 | 0,765 |
| GDN Projektion und Faltung | 21,308 | 21,134 |
| GDN Rekurrenz | 3,534 | 3,768 |
| Attention Vorbereitung und Projektion | 8,059 | 8,077 |
| Unabhängige Sparse-Attention-Arbeit | 13,189 | 13,231 |

Das letzte ausgerichtete 16.384er-Band ab 475.136 kostet gegenüber dem ersten beim Indexer 0,730 bzw. 0,731 s mehr, beim KV-Transfer je 0,359 s und bei Attention 0,083 bzw. 0,079 s mehr. Die übrigen Gruppen bleiben weitgehend stabil. Der kurze Rest benötigt allein für die alte Historie 0,190 s je Aufgabe. Die gesamte erneute Historienkopie über alle Batches kostet 5,196 bzw. 5,223 s. Ein Zusammenlegen der letzten beiden Batches könnte bei 280 höchstens einen Teil dieser 0,190 s einsparen. Wegen der zusätzlichen Seite am Anfang, größerem Scratch und längerer Wartezeit beim Abbruch hat der Versuch niedrige Priorität.

Die Lücke in diesen konkreten Gruppenläufen beträgt 52,724 bzw. 52,143 s. Keine Gruppe allein ist groß genug. Selbst eine Verdopplung der Geschwindigkeit der gesamten Expertengruppe hätte in diesen Läufen rechnerisch 97,493 bzw. 96,989 s ergeben. Gründe für die Reihenfolge der Gegenproben stehen unten. Die Zahlen sind Szenarien unter der Annahme eines vollständig exklusiven Anteils, ohne Aussage über einen Gewinn am Endpunkt.

1. Gate und Up der gerouteten Experten belegen 16,397 bzw. 16,279 s. Die Dekodierung ist bereits fusioniert. Ein kleineres Zeilentile kann den LDS-Bedarf senken und zusätzliche Gewichtslesevorgänge verursachen. Die Gegenprobe behält Eingaben, Reihenfolge und Experten-Batching bei und variiert nur die Workgroup. Ein Faktor 1,05 entspräche 0,78 bzw. 0,78 s, ein Faktor 1,15 etwa 2,14 bzw. 2,12 s. Gleiche Modellpuffer. Erste abweichende Ausgabe, Mehrbedarf über dem Budget oder kein reproduzierbarer Vorteil der ganzen Schicht beendet den Versuch.
2. Die GDN-Rekurrenz belegt 3,534 bzw. 3,768 s. Die relativen Teilzeiten für Projektion und Faltung verschieben sich zwischen den Läufen bei konstanter Gesamtzeit. Eine Variation der unabhängigen Zeilen pro Gruppe kann die Auslastung ändern. Gegenprobe mit identischer Rekurrenz und gleichem Zustand. Ein Faktor 1,05 entspräche 0,17 bzw. 0,18 s, ein Faktor 1,25 etwa 0,71 bzw. 0,75 s. Keine neuen Modellpuffer. Bei veränderten Zustandsbytes, ungünstiger Schichtzeit oder unklarem Resultat bleibt der bisherige Pfad aktiv.
3. Der Indexer wächst am schnellsten. Die Score-Berechnung belegt 9,272 bzw. 9,296 s. Eine Alternative mit gleicher WMMA-Reihenfolge und verändertem Key-Tiling muss gegen dieselben Queries und alle geordneten IDs geprüft werden. Ein Faktor 1,02 ergäbe 0,18 bzw. 0,18 s, ein Faktor 1,1 etwa 0,84 bzw. 0,85 s. Die Variante muss ohne zusätzliche Scorefläche auskommen. Bei abweichenden Scores oder IDs sowie unveränderter oder schlechterer Gruppenzeit wird sie verworfen.

## Kopierbilanz und Kalibrierung

Die Kommandoaufzeichnung prüft pro Ebene und Schicht die gepackten Adressbereiche und summiert die an Vulkan übergebenen Bereichsgrößen. Alle 124 Fenster in sweep-ledger.csv stimmen mit dem Plan überein. Die alte Historie belegt 148.154.613.760 bzw. 127.276.154.880 Byte. In beiden Fällen kommen 5.439.989.120 Byte für neue Zellen und 980.418.560 Byte für die Ringfüllung hinzu. Damit ergeben sich insgesamt 154.575.021.440 bzw. 133.696.562.560 Byte für K und V. Die lokale Indexerverschiebung von 302.008.320 Byte ist ein getrennter Vorgang. Die Zahlen beschreiben Nutzlast. Direkte Lesezugriffe auf Hostgewichte und physische PCIe-Transaktionen bleiben ohne geeignete Counter unbekannt.

Die 26 isolierten Kontrollprozesse verwendeten jeweils mindestens eine Sekunde Aufwärmzeit und neun Messungen. Die Prüfung kontrollierte alle Ausgabewörter vor und nach den Wiederholungen. Shaderhash, Spezialisierung, Wave und Treiber erlaubten den Abgleich mit den RF05-Compilerbefunden. Die alten RF05-Raten im Modus high wurden durch neue Messungen im Modus auto ersetzt. Die Matrixprobe hat vier kooperative Produkte je Wave und Iteration mit jeweils 8.192 FLOP. Die 125,16 TFLOP/s liegen oberhalb der nominellen Vergleichslinie von 123. Der beobachtete Kerntakt betrug 3.014 MHz gegenüber 2.537 bis 2.610 MHz in RF05. Diese Messung ist ein lokaler Vergleichswert für genau diesen Rechenpfad. Die unabhängigen FP32-Ketten erreichten 28,77 TFLOP/s, die abhängigen 30,15. Die Parallelität verdeckt einen Teil der Latenz.

Die lokale Kopie erreichte 724,56 GB/s für Lese- und Schreibbytes zusammen. Die tiefen Host-zu-GPU-Kopien erreichten 28,51 und 28,48 GB/s Nutzlast. Die Rückrichtung ergab bei 4.456.448 Byte 35,79 GB/s innerhalb der GPU-Markierungen und 18,54 GB/s einschließlich der Hostwartezeit. Bei 16 GT/s und 16 Lanes liegt selbst die rohe Obergrenze ohne Protokollaufwand bei 32 GB/s je Richtung. Der auffällige Wert bleibt in ceilings.csv markiert und wird als Linkgrenze ausgeschlossen. Die PCI-NUMA-Zuordnung meldete −1.

## Detailprüfung

Die Detailmessungen erfassen vier Fenster ab den Positionen 0, 245.760, 491.520 und 499.712. Die vorherige Kurzprüfung über 98.591 Positionen ist getrennt. Alle vollständigen Diagnosemodi blieben innerhalb der Warnschwelle von 3 % und lieferten die Referenzausgabe. Ein abgebrochener Versuch zählt dabei nicht als Messung.

Im Einzelbefund liegen bei RF 883 von 4.078 FP16-Zeilen und bei Code 892 von 4.078 über der nominellen Rechenlinie. Sie bleiben als ungeklärt markiert. Der Zähler verwendet zwei FLOP je FMA und keine Multiplikation der gemeinsamen Matrixarbeit mit der Lanezahl. Bei der Down-Projektion ist jede der beiden Scheiben nur halb so breit wie das Gesamtprodukt. Der Score-Pfad berücksichtigt die beiden Produkte für die geteilte Query. Ein besonders auffälliger Fall ist die Folge aus Router, Gate, Up und Gate-Skalar. Die Kommandos liegen zwischen denselben Barrieren. Die erste Marke der Folge trägt fast die ganze Laufzeit, obwohl die übrigen Dispatches ebenfalls Rechenarbeit ausführen.

Als Gegenprobe fasst joined-gemm.csv aufeinanderfolgende Matrixoperationen innerhalb einer Submission bis zur nächsten Compute-Barriere zusammen. In beiden Aufgaben lagen jeweils alle 1.078 so gebildeten Intervalle unter 123 TFLOP/s. Die gruppierten Intervalle und die nach Variante zusammengefassten Einzelzeilen haben unterschiedliche Nenner. Die Gegenprobe erklärt die Größenordnung der Auffälligkeiten, ohne rückwirkend jedem Kernel eine erfundene Einzelzeit zuzuweisen.

Für die Detailproben erreichte der Compiler bei Gate/Up mit 256, 128 bzw. 64 Threads jeweils 192 Vektorregister und acht mögliche Waves pro SIMD. Der lokale Speicherbedarf lag bei 32, 16 bzw. 8 KiB. Für GDN mit 128, 64 oder 256 Threads meldete er 16 mögliche Waves und für die drei Score-Varianten acht. Keine dieser neun Übersetzungen meldete Spills. Die Werte stammen aus dem RADV-Offlinecompiler für Navi31 und messen keine reale Auslastung.

## Einzelversuche und Entscheidung

Aus den drei vollen Detailfenstern kommen 120 Verteilungen je Aufgabe. Die echten Paare belegen jeweils 97,35 % der auf 16 aufgerundeten Expertenplätze. Pro Schicht sind im Mittel 36,6 bzw. 33,8 Experten leer und 48,8 bzw. 42,3 mit 1 bis 16 Paaren belegt. Im Rest sinkt der Anteil echter Paare auf 54,45 bzw. 54,07 %. Dennoch kostet die gesamte Expertengruppe des Rests nur 0,208 bzw. 0,198 s. Daher lag der Schwerpunkt auf den vollen Fenstern.

Nach den synthetischen Kontrollen wurden die RF-Fenster ab 0, 245.760 und 491.520 zweimal aus dem laufenden Prefill rekonstruiert. Die erste Runde nutzte eine kleinere Staging-Konfiguration. Die Wiederholung erzwingt die Serverkonfiguration mit 25.178 Plätzen. Der serielle Sweep umgeht das gewöhnliche Staging. Die Testprogramme hatten die SHA-256-Werte df6b7c5a735a003f6964b9fe19374ca57ccad916ccd54c438b79668d09e07365 und 0112312928f46c190eb1a86a3fcb56985cc13711327be42d1085381babd5dd08.

Je Test gab es zwei Aufwärmpaare und sieben gewertete Paare in wechselnder Reihenfolge. Die Schichten 6 und 36 repräsentieren Expertengewichte im Host- bzw. Gerätespeicher. Vor jedem Durchgang wurde der Zustand einschließlich der noch ausstehenden Expertenarbeit und des GDN-Zustands wiederhergestellt. Beim ersten und letzten Durchgang stimmten jeweils 406.978.560 Bytes mit der Kontrolle überein. Gemessen wurde die ganze Schicht mit ihren internen Barrieren. Die zusätzlichen Sicherungen des Testprogramms liegen außerhalb des Zeitintervalls.

Für Schicht 39 umfasst die Messung Score und Auswahl für die ersten 2.048 Queries je Fenster. Die Gegenprobe prüft 33.554.432 Scorebytes einschließlich der Masken und je nach Tiefe 523.776 oder 1.048.576 geordnete IDs. Die folgenden Werte sind Mediane der drei gepaarten Tiefenmediane aus der Wiederholung in Mikrosekunden. Positive Werte bedeuten Mehrzeit. Die Siege sind über die drei Tiefen zusammengezählt. Die Entscheidung fiel für jede Tiefe einzeln.

| Änderung | Schicht 6, Siege | Schicht 36, Siege | Schicht 39, Siege |
|---|---:|---:|---:|
| Gate/Up 128 statt 256 Threads | +6.423,2 (0/21) | −363,5 (14/21) | — |
| Gate/Up 64 statt 256 | +8.143,9 (0/21) | +507,3 (4/21) | — |
| GDN 64 statt 128 | +433,9 (9/21) | +561,0 (4/21) | — |
| GDN 256 statt 128 | +1.255,8 (6/21) | +518,6 (4/21) | — |
| Score KT 2 statt 1 | — | — | +410,1 (4/21) |
| Score KT 4 statt 1 | — | — | +740,7 (1/21) |

Keine der 30 Bedingungen erreichte in einer Runde sechs von sieben Siegen und zugleich einen Vorteil über der gepaarten MAD. Der kleine Vorteil von Gate/Up 128 auf Schicht 36 wechselte gegenüber der ersten Runde (+33,1 µs) das Vorzeichen. Alle sechs Varianten enden im Testpfad. Die Messung belegt weder einen Gewinn einer Einzelvariante am Endpunkt noch einen kombinierten Gewinn. Für eine Kombination und eine unabhängige Bestätigung gab es keinen qualifizierten neuen Build. Die 40 gültigen Endpunktläufe gehören zur Seitenwahl. Das Zeitkriterium ist dort bei beiden Layouts verfehlt.

Die Zusammenlegung der letzten 8.479 Positionen blieb eine Planerprobe. Der tatsächliche Aufwand für die wiederholte Historie von 0,190 s begrenzt den Nutzen im gewählten Layout. Der nächste kleine Versuch wäre die gemeinsame Nutzung eines entpackten IQ4_XS-Blocks für zwei aufeinanderfolgende volle Arbeitspakete desselben Experten mit je 128 Paaren. Als Gegenprobe dient der aktuelle Kernel mit einem Paket, auf beiden Speicherplatzierungen und an allen drei Tiefen. Zuerst Register, Spills, LDS, Ergebnisbytes und die vollständige Schichtzeit prüfen. Eine Änderung am Server setzt einen reproduzierbaren Vorteil voraus.

## Abnahme und Rückweg

Im 32k-Test lief das normale Release ed4f1736c5e32fd14da59625489bbf0c381ed28126358f0037634b1af2c51805 mit Solo-Decode. Der Feature-Build e35f352f lief mit MTP jeweils einmal ohne Sweep und einmal mit 280 Seiten. Alle drei lieferten für jeden der vier Schritte dieselben Antworten. Kalt und warm waren je vier von fünf Fakten korrekt. Die warme Abfrage verwendete 32.808 Positionen erneut. Nach der Änderung wurden 14.336 Positionen wiederverwendet. Antwort und IDs stimmten mit dem kalten Kontrolllauf überein. Beide Antworten enthielten einen Markdown-Codeblock um die JSON-Liste und erneut die alte alder-ID. Der strikte Parser wertete alle fünf Felder als fehlend. Keine der vier Antworten bestand das exakte G10-Kriterium. Dieser Test ist unabhängig vom 500k-Faktentest.

Die separate Needle-Suite bestand mit 24/24 gefundenen Werten, je acht pro Größenklasse. Alle 24 kalten Anfragen hatten null Präfixtreffer. Die Größenklassen 16k, 64k und 125k enthielten nach Tokenisierung 15.458 bis 15.568, 63.442 bis 63.553 und 121.922 bis 122.030 Eingabetokens. Keine Ablehnung, kein abgeschnittener Versuch und kein verlorener Wert. Die acht zusätzlichen 16k-Fälle mit aktiviertem Cache bestanden ebenfalls. Ein 64k-Versuch mit Cache wurde wegen 128 KiB Prozess-Swap verworfen. Der kalte Test lief in vier getrennten Gruppen. Die erfolgreiche Suche nach einem Einzelwert lässt die Fehler bei aktualisierten Fakten und dem Ausgabeformat offen.

Die reguläre XTX-Regression für copy, long und reason mit fünf Seeds bleibt blockiert. Schon bei 32.768 Kontextpositionen und ohne ausgelagerte Expertenschichten fehlen dem archivierten Server 39c223bc43b14dc7f30b5fa31f1c9d11095cccb70563eaf8663b27322d957920 und dem normalen Release jeweils 1.243,752 MiB für die vorgeschriebene Reserve einschließlich Sicherheitszuschlag. Ein Vergleich mit acht Hostschichten wäre ein anderer Test. Der archivierte Stand wurde im zulässigen 500k-Profil separat geprüft.

Der Rückweg im Feature-Build ist das Entfernen von PF_KV_SWEEP_PAGES für die bisherige 280er-Auswahl und von PF_KV_SWEEP für den normalen Pfad. Für den regulären Betrieb auch alle Diagnosevariablen entfernen und das Release ohne Sweep-Feature verwenden. Der Standard bleibt unverändert. Kein Zeit- oder Qualitätsnachweis für eine Freigabe.

## Prüfungen und lokale Daten

- 61 Python-Tests sowie 115 Engine-, 25 GPU- und vier Kalibrierungstests bestanden. 16 markierte Engine-Tests waren vom normalen CPU-Lauf ausgenommen. Die separaten Shaderprüfungen für Gate/Up, GDN und Score auf der XTX sind bestanden. Die CPU-Reserveprüfung enthält unter anderem 4.096, 8.193, 24.560 und 24.577 MiB als simulierte Kapazitäten.
- Formatierung, Clippy, Ruff, SPIR-V-Validierung der ausgewählten Shader und git diff --check bestanden. Das projektweite Zeilenlimit meldet drei gegenüber HEAD unveränderte Dateien. Das sind crates/agent/src/invocation.rs mit 406, crates/server/src/api/chat.rs mit 405 und tools/harness/restart_long.py mit 476 Zeilen.
- Die erneute Auswertung derselben Rohdaten erzeugte bytegleiche Tabellen und Berichte für die Zeitmessung und das Profiling. Der Replay-Bericht stimmt ebenfalls mit der Wiederholung der Auswertung überein. Das ist eine Kontrolle der Auswertung. Die beiden GPU-Replays selbst enthalten unterschiedliche Zeitwerte.
- Die Messreihen liegen lokal in bench/results/kv-sweep-final. Die Auswahlentscheidung PASS in selected-baseline.json bezeichnet ausschließlich die Festlegung der Referenz. Die vollständigen Kernel- und Intervalltabellen, Manifeste und Versuchsprotokolle bleiben lokal. Das Verzeichnis enthält außerdem SHA256SUMS. Weitere Informationen stehen in [Reproduktion](reproduction.md), [Arbeitsstand](status.csv), [Paaren](pairs.csv), [Kopierbilanz](sweep-ledger.csv) und [Replay](replay.csv).

Die drei Diagramme zeigen die [Batchdauer nach Position](prefill-depth.svg), das [FP16-Modell](roofline-fp16.svg) und das [FP32-Modell](roofline-fp32.svg). Ein Kreuz kennzeichnet einen auffälligen Wert über der lokalen Rechenlinie.
