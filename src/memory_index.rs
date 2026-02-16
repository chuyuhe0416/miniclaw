//! Vector memory index (SQLite) for high-accuracy semantic retrieval.
//!
//! Design:
//! - Source-of-truth remains markdown files (MEMORY.md and memory/*.md)
//! - SQLite stores chunks + embeddings + pointers back to (path, line range)
//! - Query: embed(query) -> cosine similarity over stored vectors (computed in Rust)

use anyhow::{anyhow, Result};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Chunk {
    pub id: i64,
    pub path: String,
    pub start_line: i64,
    pub end_line: i64,
    pub text: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub path: String,
    pub start_line: i64,
    pub end_line: i64,
    pub text: String,
    pub score: f32,
}

pub struct MemoryIndex {
    db_path: PathBuf,
}

impl MemoryIndex {
    pub fn new(workspace: impl Into<PathBuf>) -> Self {
        let workspace = workspace.into();
        let db_path = workspace.join("memory").join("index.sqlite");
        Self { db_path }
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn open(&self) -> Result<Connection> {
        if let Some(parent) = self.db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(&self.db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        self.migrate(&conn)?;
        Ok(conn)
    }

    fn migrate(&self, conn: &Connection) -> Result<()> {
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS chunks (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                path TEXT NOT NULL,
                start_line INTEGER NOT NULL,
                end_line INTEGER NOT NULL,
                text TEXT NOT NULL,
                sha256 TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_chunks_unique
                ON chunks(path, start_line, end_line);

            CREATE TABLE IF NOT EXISTS embeddings (
                chunk_id INTEGER PRIMARY KEY,
                model TEXT NOT NULL,
                dim INTEGER NOT NULL,
                vec BLOB NOT NULL,
                FOREIGN KEY(chunk_id) REFERENCES chunks(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_chunks_path ON chunks(path);
            "#,
        )?;
        Ok(())
    }

    pub fn upsert_chunk(
        &self,
        conn: &Connection,
        path: &str,
        start_line: i64,
        end_line: i64,
        text: &str,
    ) -> Result<(i64, bool)> {
        let sha256 = hex_sha256(text);
        let now = chrono::Utc::now().timestamp();

        // Find existing chunk
        let existing: Option<(i64, String)> = conn
            .query_row(
                "SELECT id, sha256 FROM chunks WHERE path=?1 AND start_line=?2 AND end_line=?3",
                params![path, start_line, end_line],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        if let Some((id, old_hash)) = existing {
            if old_hash == sha256 {
                return Ok((id, false));
            }
            conn.execute(
                "UPDATE chunks SET text=?1, sha256=?2, updated_at=?3 WHERE id=?4",
                params![text, sha256, now, id],
            )?;
            Ok((id, true))
        } else {
            conn.execute(
                "INSERT INTO chunks(path, start_line, end_line, text, sha256, updated_at) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
                params![path, start_line, end_line, text, sha256, now],
            )?;
            Ok((conn.last_insert_rowid(), true))
        }
    }

    pub fn set_embedding(&self, conn: &Connection, chunk_id: i64, model: &str, vec: &[f32]) -> Result<()> {
        let bytes = bincode::serialize(vec)?;
        conn.execute(
            "INSERT INTO embeddings(chunk_id, model, dim, vec) VALUES(?1, ?2, ?3, ?4)\
             ON CONFLICT(chunk_id) DO UPDATE SET model=excluded.model, dim=excluded.dim, vec=excluded.vec",
            params![chunk_id, model, vec.len() as i64, bytes],
        )?;
        Ok(())
    }

    pub fn all_chunks_with_embeddings(&self, conn: &Connection) -> Result<Vec<(Chunk, String, Vec<f32>)>> {
        let mut stmt = conn.prepare(
            "SELECT c.id, c.path, c.start_line, c.end_line, c.text, c.sha256, e.model, e.vec \
             FROM chunks c JOIN embeddings e ON e.chunk_id = c.id",
        )?;

        let rows = stmt.query_map([], |row| {
            let id: i64 = row.get(0)?;
            let path: String = row.get(1)?;
            let start_line: i64 = row.get(2)?;
            let end_line: i64 = row.get(3)?;
            let text: String = row.get(4)?;
            let sha256: String = row.get(5)?;
            let model: String = row.get(6)?;
            let blob: Vec<u8> = row.get(7)?;
            let vec: Vec<f32> = bincode::deserialize(&blob)
                .map_err(|e| rusqlite::Error::FromSqlConversionFailure(blob.len(), rusqlite::types::Type::Blob, Box::new(e)))?;
            Ok((
                Chunk { id, path, start_line, end_line, text, sha256 },
                model,
                vec,
            ))
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn search_cosine(
        &self,
        conn: &Connection,
        query_vec: &[f32],
        top_k: usize,
    ) -> Result<Vec<SearchHit>> {
        let rows = self.all_chunks_with_embeddings(conn)?;
        if rows.is_empty() {
            return Ok(vec![]);
        }

        let qn = l2_norm(query_vec);
        if qn == 0.0 {
            return Err(anyhow!("Query embedding has zero norm"));
        }

        let mut hits: Vec<SearchHit> = Vec::new();
        for (chunk, _model, vec) in rows {
            if vec.len() != query_vec.len() {
                continue;
            }
            let score = cosine_sim(query_vec, &vec);
            hits.push(SearchHit {
                path: chunk.path,
                start_line: chunk.start_line,
                end_line: chunk.end_line,
                text: chunk.text,
                score,
            });
        }

        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(top_k);
        Ok(hits)
    }
}

fn hex_sha256(s: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(s.as_bytes());
    let out = hasher.finalize();
    hex::encode(out)
}

fn l2_norm(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn cosine_sim(a: &[f32], b: &[f32]) -> f32 {
    let dot = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum::<f32>();
    let na = l2_norm(a);
    let nb = l2_norm(b);
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na * nb)
    }
}
