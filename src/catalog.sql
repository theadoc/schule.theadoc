CREATE TABLE IF NOT EXISTS curricula (
    id TEXT PRIMARY KEY, title TEXT NOT NULL, issuer TEXT NOT NULL,
    region TEXT NOT NULL, subject TEXT NOT NULL, school_type TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS curriculum_editions (
    id TEXT PRIMARY KEY, curriculum TEXT NOT NULL REFERENCES curricula(id),
    label TEXT NOT NULL, source TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS curriculum_entries (
    id TEXT PRIMARY KEY, edition TEXT NOT NULL REFERENCES curriculum_editions(id),
    parent TEXT REFERENCES curriculum_entries(id), position INTEGER NOT NULL, label TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS draft_curriculum_entries (
    draft TEXT NOT NULL REFERENCES drafts(id), entry TEXT NOT NULL REFERENCES curriculum_entries(id),
    relevance INTEGER NOT NULL DEFAULT 2 CHECK (relevance BETWEEN 1 AND 3),
    PRIMARY KEY (draft, entry)
);
CREATE TABLE IF NOT EXISTS catalog_revisions (
    id TEXT PRIMARY KEY, draft TEXT NOT NULL REFERENCES drafts(id), title TEXT NOT NULL,
    brief TEXT NOT NULL, files TEXT NOT NULL, package TEXT NOT NULL, byline TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS catalog_revision_entries (
    revision TEXT NOT NULL REFERENCES catalog_revisions(id), entry TEXT NOT NULL REFERENCES curriculum_entries(id),
    relevance INTEGER NOT NULL DEFAULT 2 CHECK (relevance BETWEEN 1 AND 3),
    PRIMARY KEY (revision, entry)
);
CREATE TABLE IF NOT EXISTS catalog_listings (
    id TEXT PRIMARY KEY, draft TEXT UNIQUE NOT NULL REFERENCES drafts(id),
    revision TEXT NOT NULL REFERENCES catalog_revisions(id), enabled INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS catalog_copies (
    draft TEXT PRIMARY KEY REFERENCES drafts(id), source TEXT NOT NULL REFERENCES catalog_revisions(id)
);
CREATE TABLE IF NOT EXISTS teacher_editions (
    teacher TEXT NOT NULL REFERENCES teachers(id), edition TEXT NOT NULL REFERENCES curriculum_editions(id),
    PRIMARY KEY (teacher, edition)
);
