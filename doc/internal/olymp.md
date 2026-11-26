# Olymp und Thia Interaktiv

Thia Interaktiv hat derzeit keine Olymp-Anbindung. Lehrkraftkonten und Veröffentlichungen liegen in der eigenen SQLite-Datenbank. Antworten und Lernfortschritt bleiben auf dem Gerät. Die Variablen `THIA_TEACHER_ORIGIN` und `THIA_LESSON_ORIGIN` gehören zu Interaktiv.

Der aktuelle Olymp-Dienst ist unter `https://gestalter.koljasam.com` erreichbar. Falls Interaktiv später Lernfortschritt synchronisiert, sollte der Browser `/v1/` auf derselben öffentlichen Origin aufrufen. Ein Reverse Proxy leitet diese Anfragen mit unverändertem Pfad an die separat konfigurierte Olymp-Origin weiter. Bei einem Olymp-Domainwechsel wird dann das Proxy-Ziel aktualisiert. Bei einem Umzug derselben Olymp-Instanz müssen die SQLite-Datenbank und die zugehörige Datei `opaque-setup-v1` gemeinsam übernommen werden.
