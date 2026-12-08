## Teststrategie

- Prüfe Verträge, wesentliche Risiken und Regressionen. Ergänze einen Test, wenn er wichtiges Verhalten absichert.
- Führe schnelle Unit-Tests zuerst aus. Setze teure Ende-zu-Ende-Tests gezielt für wichtige Abläufe oder Integrationsrisiken ein, die kleinere Tests nicht abdecken können.
- Prüfe jedes Verhalten auf der niedrigsten geeigneten Ebene und vermeide doppelte Abdeckung. Prüfe beobachtbares Verhalten und öffentliche Verträge statt Implementierungsdetails.
- Beobachte die Laufzeit der Testsuite und halte die Rückmeldung schnell. Kennzeichne wackelige Tests und behebe ihre Ursache, statt sie bis zum Erfolg zu wiederholen.

## CI

- Führe günstige Prüfungen vor dem Merge aus. Führe teure Prüfungen nur bei Bedarf aus, gegebenenfalls nach dem Merge oder auf Abruf.
- Beschränke Jobs auf betroffene Pfade. Reine Dokumentationsänderungen brauchen weder einen Build noch die volle Testsuite.
- Nutze Caches für Abhängigkeiten und wiederverwendbare Build-Ergebnisse.
- Fasse aufeinanderfolgende Merges in einem Lauf zusammen, der ihre gemeinsamen Änderungen abdeckt.
- Melde übersprungene Prüfungen als übersprungen. Ein übersprungener Lauf darf nie als bestanden erscheinen.
- Wähle klare Statusnamen, an denen die jeweiligen Prüfungen erkennbar sind.
