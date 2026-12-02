# Olymp and schule.theadoc

schule.theadoc has no Olymp integration yet. Teacher accounts and publications live in its own SQLite database. Answers and progress stay on the device. `THIA_TEACHER_ORIGIN` and `THIA_LESSON_ORIGIN` configure the workshop and exercise addresses.

Olymp runs at `https://olymp.theadoc.de`. If schule.theadoc later syncs progress, the browser should call `/v1/` on its own public origin, and a reverse proxy forwards those requests with the path unchanged to the Olymp origin, as theadoc does. When Olymp moves to another domain, only the proxy target changes. When the same Olymp instance moves to another server, its SQLite database and the matching `opaque-setup-v1` file must move together.
