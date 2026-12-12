CREATE TABLE daily_stats (
    day TEXT NOT NULL,
    version TEXT NOT NULL,
    os TEXT NOT NULL,
    renderer TEXT NOT NULL,
    dist TEXT NOT NULL,
    dau INTEGER NOT NULL DEFAULT 0,
    wau INTEGER NOT NULL DEFAULT 0,
    mau INTEGER NOT NULL DEFAULT 0,
    new_users INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, version, os, renderer, dist)
) WITHOUT ROWID;

CREATE TABLE daily_feature_stats (
    day TEXT NOT NULL,
    feature TEXT NOT NULL,
    count INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (day, feature)
) WITHOUT ROWID;
