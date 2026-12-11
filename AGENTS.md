# schule.theadoc

A teacher describes an interactive exercise in German, works on it with a web coding agent through MCP, previews it and shares a link with students. A student opens the link directly into the exercise. Keep both the interface and generated exercises German.

Let exercises be small, self-contained web projects with an iframe player. Own the generation contract, workshop and publishing lifecycle here. The teacher controls publication. Keep learner answers and progress on the device. The student player opens without an account, catalog, settings or links into other learning activities.

## Boundaries

Operate independently of Olymp and the other product repos. Use a pinned theadoc-core schema only when an actual exercise benefits from its semantics. Compatibility with future content transfers can grow out of concrete examples. Teacher authentication and draft ownership belong to this service.

## Guidelines

Always commit cleanly to main. Never create feature branches or leave branches lying around.
The related repositories are checked out as siblings, read them when relevant.
Keep the app professional, slim, and appropriate for German teachers (who are not techies, and not impressed by pretending to be an American startup).
The goal of this app to make truly *interactive*, learning-per-minute interactive exercises, not be the millionth dreary flashcard app.
