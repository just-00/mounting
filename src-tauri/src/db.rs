use crate::config::db_path;
use crate::models::{
    MediaRecord, NormalizedRoute, NoteRecord, PoiRecord, RouteRecord, SpotRecord,
};
use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;
use std::time::Duration;
use uuid::Uuid;

pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn open(root: &Path) -> Result<Self> {
        let path = db_path(root);
        let conn = Connection::open(path).context("open database")?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS poi (
                poi_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                city_code TEXT NOT NULL,
                city_name TEXT NOT NULL,
                province_name TEXT NOT NULL,
                latitude REAL NOT NULL,
                longitude REAL NOT NULL,
                address TEXT NOT NULL DEFAULT '',
                types TEXT NOT NULL DEFAULT '',
                cover_url TEXT NOT NULL DEFAULT '',
                fetched_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_poi_city ON poi(city_code);

            CREATE TABLE IF NOT EXISTS spots (
                id TEXT PRIMARY KEY,
                poi_id TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL,
                city_name TEXT NOT NULL,
                province_name TEXT NOT NULL,
                cover_url TEXT NOT NULL DEFAULT '',
                favorited INTEGER NOT NULL DEFAULT 0,
                visited INTEGER NOT NULL DEFAULT 0,
                visited_at TEXT,
                favorited_at TEXT
            );

            CREATE TABLE IF NOT EXISTS routes (
                id TEXT PRIMARY KEY,
                provider TEXT NOT NULL,
                external_id TEXT NOT NULL,
                title TEXT NOT NULL,
                distance REAL,
                elevation_gain REAL,
                duration TEXT,
                difficulty TEXT,
                cover_url TEXT,
                track_preview_url TEXT,
                source_url TEXT NOT NULL,
                popularity INTEGER,
                location TEXT,
                author TEXT,
                published_at TEXT,
                likes INTEGER,
                collections INTEGER,
                favorited INTEGER NOT NULL DEFAULT 0,
                visited INTEGER NOT NULL DEFAULT 0,
                visited_at TEXT,
                favorited_at TEXT,
                UNIQUE(provider, external_id)
            );

            CREATE TABLE IF NOT EXISTS notes (
                id TEXT PRIMARY KEY,
                entity_type TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                content TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS media (
                id TEXT PRIMARY KEY,
                entity_type TEXT NOT NULL,
                entity_id TEXT NOT NULL,
                file_path TEXT NOT NULL,
                media_type TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS daily_recommendations (
                date TEXT PRIMARY KEY,
                poi_id TEXT NOT NULL,
                region_snapshot TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS route_cache (
                cache_key TEXT PRIMARY KEY,
                provider TEXT NOT NULL,
                file_path TEXT NOT NULL,
                fetched_at TEXT NOT NULL,
                expires_at TEXT NOT NULL
            );
            ",
        )?;
        self.ensure_column("routes", "location", "TEXT")?;
        self.ensure_column("routes", "author", "TEXT")?;
        self.ensure_column("routes", "published_at", "TEXT")?;
        self.ensure_column("routes", "likes", "INTEGER")?;
        self.ensure_column("routes", "collections", "INTEGER")?;
        Ok(())
    }

    fn ensure_column(&self, table: &str, column: &str, decl: &str) -> Result<()> {
        let mut stmt = self.conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let exists = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .filter_map(|name| name.ok())
            .any(|name| name == column);
        if !exists {
            self.conn
                .execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"), [])?;
        }
        Ok(())
    }

    pub fn upsert_poi(&self, poi: &PoiRecord, fetched_at: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO poi (poi_id, name, city_code, city_name, province_name, latitude, longitude, address, types, cover_url, fetched_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(poi_id) DO UPDATE SET
               name=excluded.name, city_code=excluded.city_code, city_name=excluded.city_name,
               province_name=excluded.province_name, latitude=excluded.latitude, longitude=excluded.longitude,
               address=excluded.address, types=excluded.types,
               cover_url=CASE WHEN excluded.cover_url != '' THEN excluded.cover_url ELSE poi.cover_url END,
               fetched_at=excluded.fetched_at",
            params![
                poi.poi_id,
                poi.name,
                poi.city_code,
                poi.city_name,
                poi.province_name,
                poi.latitude,
                poi.longitude,
                poi.address,
                poi.types,
                poi.cover_url,
                fetched_at,
            ],
        )?;
        Ok(())
    }

    pub fn delete_poi_by_city(&self, city_code: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM poi WHERE city_code = ?1", params![city_code])?;
        Ok(())
    }

    pub fn get_pois_by_city(&self, city_code: &str) -> Result<Vec<PoiRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.poi_id, p.name, p.city_code, p.city_name, p.province_name, p.latitude, p.longitude,
                    p.address, p.types, p.cover_url,
                    COALESCE(s.favorited, 0), COALESCE(s.visited, 0), s.id
             FROM poi p
             LEFT JOIN spots s ON s.poi_id = p.poi_id
             WHERE p.city_code = ?1
             ORDER BY p.name",
        )?;
        let rows = stmt.query_map(params![city_code], |row| {
            Ok(PoiRecord {
                poi_id: row.get(0)?,
                name: row.get(1)?,
                city_code: row.get(2)?,
                city_name: row.get(3)?,
                province_name: row.get(4)?,
                latitude: row.get(5)?,
                longitude: row.get(6)?,
                address: row.get(7)?,
                types: row.get(8)?,
                cover_url: row.get(9)?,
                favorited: row.get::<_, i32>(10)? != 0,
                visited: row.get::<_, i32>(11)? != 0,
                spot_id: row.get(12)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn get_pois_by_city_codes(&self, city_codes: &[String]) -> Result<Vec<PoiRecord>> {
        let mut all = Vec::new();
        for code in city_codes {
            all.extend(self.get_pois_by_city(code)?);
        }
        Ok(all)
    }

    pub fn get_poi_by_id(&self, poi_id: &str) -> Result<Option<PoiRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.poi_id, p.name, p.city_code, p.city_name, p.province_name, p.latitude, p.longitude,
                    p.address, p.types, p.cover_url,
                    COALESCE(s.favorited, 0), COALESCE(s.visited, 0), s.id
             FROM poi p
             LEFT JOIN spots s ON s.poi_id = p.poi_id
             WHERE p.poi_id = ?1",
        )?;
        stmt.query_row(params![poi_id], |row| {
            Ok(PoiRecord {
                poi_id: row.get(0)?,
                name: row.get(1)?,
                city_code: row.get(2)?,
                city_name: row.get(3)?,
                province_name: row.get(4)?,
                latitude: row.get(5)?,
                longitude: row.get(6)?,
                address: row.get(7)?,
                types: row.get(8)?,
                cover_url: row.get(9)?,
                favorited: row.get::<_, i32>(10)? != 0,
                visited: row.get::<_, i32>(11)? != 0,
                spot_id: row.get(12)?,
            })
        })
        .optional()
        .map_err(Into::into)
    }

    pub fn ensure_spot(&self, poi: &PoiRecord) -> Result<String> {
        if let Some(existing) = self.conn.query_row(
            "SELECT id FROM spots WHERE poi_id = ?1",
            params![poi.poi_id],
            |row| row.get::<_, String>(0),
        ).optional()? {
            return Ok(existing);
        }
        let id = Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO spots (id, poi_id, name, city_name, province_name, cover_url) VALUES (?1,?2,?3,?4,?5,?6)",
            params![id, poi.poi_id, poi.name, poi.city_name, poi.province_name, poi.cover_url],
        )?;
        Ok(id)
    }

    pub fn toggle_spot_favorite(&self, poi: &PoiRecord) -> Result<bool> {
        let id = self.ensure_spot(poi)?;
        let now = chrono::Local::now().to_rfc3339();
        let current: i32 = self.conn.query_row(
            "SELECT favorited FROM spots WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        let next = if current == 0 { 1 } else { 0 };
        self.conn.execute(
            "UPDATE spots SET favorited = ?1, favorited_at = CASE WHEN ?1 = 1 THEN ?2 ELSE favorited_at END WHERE id = ?3",
            params![next, now, id],
        )?;
        Ok(next != 0)
    }

    pub fn toggle_spot_visited(&self, poi: &PoiRecord) -> Result<bool> {
        let id = self.ensure_spot(poi)?;
        let now = chrono::Local::now().to_rfc3339();
        let current: i32 = self.conn.query_row(
            "SELECT visited FROM spots WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        let next = if current == 0 { 1 } else { 0 };
        self.conn.execute(
            "UPDATE spots SET visited = ?1, visited_at = CASE WHEN ?1 = 1 THEN ?2 ELSE visited_at END WHERE id = ?3",
            params![next, now, id],
        )?;
        Ok(next != 0)
    }

    pub fn ensure_route(&self, route: &NormalizedRoute) -> Result<String> {
        if let Some(existing) = self.conn.query_row(
            "SELECT id FROM routes WHERE provider = ?1 AND external_id = ?2",
            params![route.provider, route.external_id],
            |row| row.get::<_, String>(0),
        ).optional()? {
            self.conn.execute(
                "UPDATE routes SET title=?1, distance=?2, elevation_gain=?3, duration=?4, difficulty=?5,
                 cover_url=?6, track_preview_url=?7, source_url=?8, popularity=?9, location=?10, author=?11,
                 published_at=?12, likes=?13, collections=?14 WHERE id=?15",
                params![
                    route.title,
                    route.distance,
                    route.elevation_gain,
                    route.duration,
                    route.difficulty,
                    route.cover_url,
                    route.track_preview_url,
                    route.source_url,
                    route.popularity,
                    route.location,
                    route.author,
                    route.published_at,
                    route.likes,
                    route.collections,
                    existing,
                ],
            )?;
            return Ok(existing);
        }
        let id = Uuid::new_v4().to_string();
        self.conn.execute(
            "INSERT INTO routes (id, provider, external_id, title, distance, elevation_gain, duration, difficulty,
             cover_url, track_preview_url, source_url, popularity, location, author, published_at, likes, collections)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            params![
                id,
                route.provider,
                route.external_id,
                route.title,
                route.distance,
                route.elevation_gain,
                route.duration,
                route.difficulty,
                route.cover_url,
                route.track_preview_url,
                route.source_url,
                route.popularity,
                route.location,
                route.author,
                route.published_at,
                route.likes,
                route.collections,
            ],
        )?;
        Ok(id)
    }

    pub fn toggle_route_favorite(&self, route: &NormalizedRoute) -> Result<bool> {
        let id = self.ensure_route(route)?;
        let now = chrono::Local::now().to_rfc3339();
        let current: i32 = self.conn.query_row(
            "SELECT favorited FROM routes WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        let next = if current == 0 { 1 } else { 0 };
        self.conn.execute(
            "UPDATE routes SET favorited = ?1, favorited_at = CASE WHEN ?1 = 1 THEN ?2 ELSE favorited_at END WHERE id = ?3",
            params![next, now, id],
        )?;
        Ok(next != 0)
    }

    pub fn toggle_route_visited(&self, route: &NormalizedRoute) -> Result<bool> {
        let id = self.ensure_route(route)?;
        let now = chrono::Local::now().to_rfc3339();
        let current: i32 = self.conn.query_row(
            "SELECT visited FROM routes WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        let next = if current == 0 { 1 } else { 0 };
        self.conn.execute(
            "UPDATE routes SET visited = ?1, visited_at = CASE WHEN ?1 = 1 THEN ?2 ELSE visited_at END WHERE id = ?3",
            params![next, now, id],
        )?;
        Ok(next != 0)
    }

    pub fn get_spots(&self, favorited: Option<bool>, visited: Option<bool>) -> Result<Vec<SpotRecord>> {
        let mut sql = String::from(
            "SELECT id, poi_id, name, city_name, province_name, cover_url, favorited, visited, visited_at, favorited_at FROM spots WHERE 1=1",
        );
        if favorited.is_some() {
            sql.push_str(" AND favorited = 1");
        }
        if visited.is_some() {
            sql.push_str(" AND visited = 1");
        }
        sql.push_str(" ORDER BY COALESCE(visited_at, favorited_at, id) DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            Ok(SpotRecord {
                id: row.get(0)?,
                poi_id: row.get(1)?,
                name: row.get(2)?,
                city_name: row.get(3)?,
                province_name: row.get(4)?,
                cover_url: row.get(5)?,
                favorited: row.get::<_, i32>(6)? != 0,
                visited: row.get::<_, i32>(7)? != 0,
                visited_at: row.get(8)?,
                favorited_at: row.get(9)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn get_routes(&self, favorited: Option<bool>, visited: Option<bool>) -> Result<Vec<RouteRecord>> {
        let mut sql = String::from(
            "SELECT id, provider, external_id, title, distance, elevation_gain, duration, difficulty,
                    cover_url, track_preview_url, source_url, popularity, location, author, published_at,
                    likes, collections, favorited, visited, visited_at, favorited_at
             FROM routes WHERE 1=1",
        );
        if favorited.is_some() {
            sql.push_str(" AND favorited = 1");
        }
        if visited.is_some() {
            sql.push_str(" AND visited = 1");
        }
        sql.push_str(" ORDER BY COALESCE(visited_at, favorited_at, id) DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], map_route_record)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn get_route_by_provider(&self, provider: &str, external_id: &str) -> Result<Option<RouteRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, provider, external_id, title, distance, elevation_gain, duration, difficulty,
                    cover_url, track_preview_url, source_url, popularity, location, author, published_at,
                    likes, collections, favorited, visited, visited_at, favorited_at
             FROM routes WHERE provider = ?1 AND external_id = ?2",
        )?;
        stmt.query_row(params![provider, external_id], map_route_record)
            .optional()
            .map_err(Into::into)
    }

    pub fn add_note(&self, entity_type: &str, entity_id: &str, content: &str) -> Result<NoteRecord> {
        let id = Uuid::new_v4().to_string();
        let created_at = chrono::Local::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO notes (id, entity_type, entity_id, content, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![id, entity_type, entity_id, content, created_at],
        )?;
        Ok(NoteRecord {
            id,
            entity_type: entity_type.into(),
            entity_id: entity_id.into(),
            content: content.into(),
            created_at,
        })
    }

    pub fn get_notes(&self, entity_type: &str, entity_id: &str) -> Result<Vec<NoteRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, entity_type, entity_id, content, created_at FROM notes
             WHERE entity_type = ?1 AND entity_id = ?2 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![entity_type, entity_id], |row| {
            Ok(NoteRecord {
                id: row.get(0)?,
                entity_type: row.get(1)?,
                entity_id: row.get(2)?,
                content: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn add_media(
        &self,
        entity_type: &str,
        entity_id: &str,
        file_path: &str,
        media_type: &str,
    ) -> Result<MediaRecord> {
        let id = Uuid::new_v4().to_string();
        let created_at = chrono::Local::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO media (id, entity_type, entity_id, file_path, media_type, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
            params![id, entity_type, entity_id, file_path, media_type, created_at],
        )?;
        Ok(MediaRecord {
            id,
            entity_type: entity_type.into(),
            entity_id: entity_id.into(),
            file_path: file_path.into(),
            media_type: media_type.into(),
            created_at,
        })
    }

    pub fn get_media(&self, entity_type: &str, entity_id: &str) -> Result<Vec<MediaRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, entity_type, entity_id, file_path, media_type, created_at FROM media
             WHERE entity_type = ?1 AND entity_id = ?2 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![entity_type, entity_id], |row| {
            Ok(MediaRecord {
                id: row.get(0)?,
                entity_type: row.get(1)?,
                entity_id: row.get(2)?,
                file_path: row.get(3)?,
                media_type: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn get_daily_poi_id(&self, date: &str) -> Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT poi_id FROM daily_recommendations WHERE date = ?1",
                params![date],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn set_daily_recommendation(
        &self,
        date: &str,
        poi_id: &str,
        region_snapshot: &str,
    ) -> Result<()> {
        let created_at = chrono::Local::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO daily_recommendations (date, poi_id, region_snapshot, created_at) VALUES (?1,?2,?3,?4)
             ON CONFLICT(date) DO NOTHING",
            params![date, poi_id, region_snapshot, created_at],
        )?;
        Ok(())
    }

    pub fn clear_route_cache_index(&self) -> Result<()> {
        self.conn.execute("DELETE FROM route_cache", [])?;
        Ok(())
    }
}

fn map_route_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<RouteRecord> {
    Ok(RouteRecord {
        id: row.get(0)?,
        provider: row.get(1)?,
        external_id: row.get(2)?,
        title: row.get(3)?,
        distance: row.get(4)?,
        elevation_gain: row.get(5)?,
        duration: row.get(6)?,
        difficulty: row.get(7)?,
        cover_url: row.get(8)?,
        track_preview_url: row.get(9)?,
        source_url: row.get(10)?,
        popularity: row.get(11)?,
        location: row.get(12)?,
        author: row.get(13)?,
        published_at: row.get(14)?,
        likes: row.get(15)?,
        collections: row.get(16)?,
        favorited: row.get::<_, i32>(17)? != 0,
        visited: row.get::<_, i32>(18)? != 0,
        visited_at: row.get(19)?,
        favorited_at: row.get(20)?,
    })
}
