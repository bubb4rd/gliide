-- Version 22: Clipped external profiles (LinkedIn, GitHub, portfolios, social bios) remembered for Home chat.
-- Each row represents one profile (`canonical_url`, e.g. `https://www.linkedin.com/in/handle`) and stores one or more
-- captured pages in `pages_json` so sub-pages like `/details/skills/` merge cleanly alongside the main page.
DROP TABLE IF EXISTS profile_fix_states;
DROP TABLE IF EXISTS profile_audits;
DROP TABLE IF EXISTS linkedin_profiles;

CREATE TABLE IF NOT EXISTS clipped_profiles (
    id TEXT PRIMARY KEY,
    platform TEXT NOT NULL,
    label TEXT NOT NULL,
    canonical_url TEXT NOT NULL UNIQUE,
    pages_json TEXT NOT NULL,
    captured_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS clipped_profiles_updated ON clipped_profiles (updated_at DESC);
