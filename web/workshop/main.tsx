import { render } from "preact";
import wordmark from "../../vendor/theadoc-brand/theadoc-schule.svg";
import { DraftView } from "./draft";
import { Settings } from "./settings";
import { Sidebar } from "./sidebar";
import { curriculum, notice, openId, profile, report, show, start, view, type View } from "./store";

function NavLink({ to, href, children }: { to: View; href: string; children: string }) {
  return (
    <a href={href} aria-current={view.value === to ? "page" : undefined}
      onClick={event => { event.preventDefault(); show(to); }}>{children}</a>
  );
}

function App() {
  const loaded = curriculum.value && profile.value;
  return (
    <>
      <header class="top">
        <a class="brand" href="/workshop" dangerouslySetInnerHTML={{ __html: wordmark }} />
        <nav>
          <NavLink to="drafts" href="/workshop">Werkstatt</NavLink>
          <a href="/catalog">Übungskatalog</a>
          <NavLink to="settings" href="/workshop?view=einstellungen">Einstellungen</NavLink>
          <form action="/logout" method="post"><button class="quiet small">Abmelden</button></form>
        </nav>
      </header>
      {loaded ? (
        <main class="layout">
          <Sidebar />
          <section class="work" aria-label={view.value === "settings" ? "Einstellungen" : "Geöffneter Entwurf"}>
            <p class="notice" role="status" hidden={!notice.value}>{notice.value}</p>
            {view.value === "settings" ? <Settings />
              : openId.value ? <DraftView />
              : (
                <div class="empty-state">
                  <h2>Kein Entwurf geöffnet</h2>
                  <p>Wähle links einen Entwurf oder lege einen neuen an. Im <a href="/catalog">Übungskatalog</a> findest du Übungen anderer Lehrkräfte zum Übernehmen.</p>
                </div>
              )}
          </section>
        </main>
      ) : (
        <main class="layout"><p class="hint" role="status">{notice.value || "Werkstatt wird geladen …"}</p></main>
      )}
    </>
  );
}

render(<App />, document.getElementById("app")!);
start().catch(report);
