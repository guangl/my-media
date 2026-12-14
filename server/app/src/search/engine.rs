use super::{
    Change,
    text::{Text, grams, normalize, spelling},
};
use std::path::Path;
use tantivy::{
    DocAddress, DocSet, Index, IndexReader, IndexWriter, ReloadPolicy, TERMINATED, TantivyDocument,
    TantivyError, Term,
    directory::error::OpenReadError,
    query::{BooleanQuery, EnableScoring, FuzzyTermQuery, Occur, Query, TermQuery},
    schema::{Field, IndexRecordOption, STORED, STRING, Schema, Value},
};

pub(super) type Error = Box<dyn std::error::Error + Send + Sync>;
const MAX_HITS: usize = 512;

#[derive(Clone, Copy)]
struct Fields {
    id: Field,
    library: Field,
    gram: Field,
    spelling: Field,
    data: Field,
}

impl Fields {
    fn build() -> (Schema, Self) {
        let mut schema = Schema::builder();
        let fields = Self {
            id: schema.add_text_field("id", STRING | STORED),
            library: schema.add_text_field("library", STRING),
            spelling: schema.add_text_field("spelling", STRING),
            gram: schema.add_text_field("gram", STRING),
            data: schema.add_text_field("data", STORED),
        };
        (schema.build(), fields)
    }
}

pub(super) struct Engine {
    writer: IndexWriter,
    reader: IndexReader,
    fields: Fields,
    pub cursor: i64,
}

#[derive(Clone)]
pub(super) struct Snapshot {
    searcher: tantivy::Searcher,
    fields: Fields,
    pub cursor: i64,
}

impl Engine {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let (schema, fields) = Fields::build();
        std::fs::create_dir_all(path)?;
        let index = if path.join("meta.json").exists() {
            let existing = Index::open_in_dir(path).and_then(|index| {
                if index.validate_checksum()?.is_empty() {
                    Ok(Some(index))
                } else {
                    Ok(None)
                }
            });
            match existing {
                Ok(Some(index)) => index,
                Ok(None)
                | Err(
                    TantivyError::DataCorruption(_)
                    | TantivyError::OpenReadError(OpenReadError::FileDoesNotExist(_)),
                ) => {
                    // Preserve evidence. Permission errors and writer lock contention
                    // must never cause an existing index to be moved.
                    let backup = path.with_extension(format!(
                        "damaged-{}",
                        chrono::Utc::now().timestamp_micros()
                    ));
                    std::fs::rename(path, &backup)?;
                    tracing::warn!(?backup, "replaying search index from published events");
                    std::fs::create_dir(path)?;
                    Index::create_in_dir(path, schema.clone())?
                }
                Err(e) => return Err(e.into()),
            }
        } else {
            Index::create_in_dir(path, schema.clone())?
        };
        if index.schema() != schema {
            return Err("incompatible index".into());
        }
        let cursor = index
            .load_metas()?
            .payload
            .as_deref()
            .unwrap_or("0")
            .parse()?;
        let reader = index
            .reader_builder()
            .reload_policy(ReloadPolicy::Manual)
            .try_into()?;
        let writer = index.writer_with_num_threads(1, 32_000_000)?;
        Ok(Self {
            writer,
            reader,
            fields,
            cursor,
        })
    }

    pub fn apply(mut self, changes: Vec<Change>) -> Result<Self, Error> {
        let f = self.fields;
        for c in changes {
            self.cursor = self.cursor.max(c.seq);
            self.writer.delete_term(Term::from_field_text(f.id, &c.id));
            if c.library.is_empty() {
                continue;
            }
            let text = Text::new(&c.title, &c.series, &c.external, &c.other);
            let mut doc = TantivyDocument::default();
            doc.add_text(f.id, c.id);
            doc.add_text(f.library, c.library);
            doc.add_text(f.data, serde_json::to_string(&text)?);
            for name in text.spellings() {
                doc.add_text(f.spelling, name);
            }
            for gram in text.tokens() {
                doc.add_text(f.gram, gram);
            }
            self.writer.add_document(doc)?;
        }
        // The published position and the changes become durable in one Tantivy commit.
        let mut commit = self.writer.prepare_commit()?;
        commit.set_payload(&self.cursor.to_string());
        commit.commit()?;
        self.reader.reload()?;
        Ok(self)
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            searcher: self.reader.searcher(),
            fields: self.fields,
            cursor: self.cursor,
        }
    }
}

impl Snapshot {
    pub fn find(&self, library: &str, q: &str) -> Result<Option<Vec<String>>, Error> {
        let q = normalize(q);
        let hits = self.lookup(library, &q, false)?;
        // Only relax a verified miss. A broad query must still fall back to SQL.
        if hits.as_ref().is_some_and(Vec::is_empty) && spelling(&q) {
            return self.lookup(library, &q, true);
        }
        Ok(hits)
    }

    fn lookup(&self, library: &str, q: &str, fuzzy: bool) -> Result<Option<Vec<String>>, Error> {
        let f = self.fields;
        let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        let mut require = |field, value: &str| {
            clauses.push((
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(field, value),
                    IndexRecordOption::Basic,
                )),
            ))
        };
        require(f.library, library);
        if fuzzy {
            clauses.push((
                Occur::Must,
                Box::new(FuzzyTermQuery::new(
                    Term::from_field_text(f.spelling, q),
                    1,
                    true,
                )),
            ));
        } else {
            for gram in grams(q) {
                require(f.gram, &gram);
            }
        }
        // Scores are recomputed from full substrings below. Stop as soon as
        // the candidate bound is exceeded rather than scoring the entire library.
        let weight = BooleanQuery::new(clauses)
            .weight(EnableScoring::disabled_from_searcher(&self.searcher))?;
        let mut hits = Vec::new();
        for (ord, segment) in self.searcher.segment_readers().iter().enumerate() {
            let mut docs = weight.scorer(segment, 1.0)?;
            while docs.doc() != TERMINATED {
                if !segment.is_deleted(docs.doc()) {
                    if hits.len() == MAX_HITS {
                        return Ok(None);
                    }
                    hits.push(DocAddress::new(ord as u32, docs.doc()));
                }
                docs.advance();
            }
        }
        let mut ranked = Vec::new();
        for addr in hits {
            let doc: TantivyDocument = self.searcher.doc(addr)?;
            let rank = if fuzzy {
                Some(7)
            } else {
                let raw = doc
                    .get_first(f.data)
                    .and_then(|v| v.as_str())
                    .ok_or("missing text")?;
                let text: Text = serde_json::from_str(raw)?;
                text.rank(q)
            };
            if let Some(rank) = rank {
                let id = doc
                    .get_first(f.id)
                    .and_then(|v| v.as_str())
                    .ok_or("missing id")?;
                ranked.push((rank, id.to_owned()));
            }
        }
        ranked.sort_unstable();
        Ok(Some(ranked.into_iter().map(|(_, id)| id).collect()))
    }
}
