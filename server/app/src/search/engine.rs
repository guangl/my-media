use super::{
    Change,
    ranking::{Candidate, order},
    text::{Rank, Text, allows_typo, fold, grams},
};
use std::{collections::BTreeSet, path::Path};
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

    pub fn reset(path: &Path) -> Result<Self, Error> {
        let mut engine = Self::open(path)?;
        engine.writer.delete_all_documents()?;
        engine.cursor = 0;
        engine.apply(Vec::new())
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
            for spelling in text.spellings() {
                doc.add_text(f.spelling, spelling);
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
    fn hits(
        &self,
        library: &str,
        matches: Box<dyn Query>,
        limit: usize,
    ) -> Result<Option<Vec<DocAddress>>, Error> {
        let clauses = vec![
            (
                Occur::Must,
                Box::new(TermQuery::new(
                    Term::from_field_text(self.fields.library, library),
                    IndexRecordOption::Basic,
                )) as Box<dyn Query>,
            ),
            (Occur::Must, matches),
        ];
        // Scores are recomputed from full substrings below. Stop as soon as
        // the candidate bound is exceeded rather than scoring the entire library.
        let weight = BooleanQuery::new(clauses)
            .weight(EnableScoring::disabled_from_searcher(&self.searcher))?;
        let mut hits = Vec::new();
        for (ord, segment) in self.searcher.segment_readers().iter().enumerate() {
            let mut docs = weight.scorer(segment, 1.0)?;
            while docs.doc() != TERMINATED {
                if !segment.is_deleted(docs.doc()) {
                    if hits.len() == limit {
                        return Ok(None);
                    }
                    hits.push(DocAddress::new(ord as u32, docs.doc()));
                }
                docs.advance();
            }
        }
        Ok(Some(hits))
    }

    pub fn find(&self, library: &str, q: &str) -> Result<Option<Vec<String>>, Error> {
        let f = self.fields;
        let q = q.to_lowercase();
        let folded = fold(&q);
        let term = |field, value: &str| -> Box<dyn Query> {
            Box::new(TermQuery::new(
                Term::from_field_text(field, value),
                IndexRecordOption::Basic,
            ))
        };
        let phrase = |value: &str| -> Box<dyn Query> {
            Box::new(BooleanQuery::intersection(
                grams(value).iter().map(|g| term(f.gram, g)).collect(),
            ))
        };
        let mut variants = vec![q.as_str()];
        if folded != q && folded.chars().count() >= 2 {
            variants.push(&folded);
        }
        let matches = BooleanQuery::union(variants.iter().map(|v| phrase(v)).collect());
        let Some(hits) = self.hits(library, Box::new(matches), MAX_HITS)? else {
            return Ok(None);
        };
        let mut ranked = Vec::new();
        for addr in hits {
            let doc: TantivyDocument = self.searcher.doc(addr)?;
            let raw = doc
                .get_first(f.data)
                .and_then(|v| v.as_str())
                .ok_or("missing text")?;
            let text: Text = serde_json::from_str(raw)?;
            if let Some(rank) = variants
                .iter()
                .filter_map(|v| {
                    text.rank(v).map(|rank| match rank {
                        Rank::Exact if *v != q => Rank::Equivalent,
                        _ => rank,
                    })
                })
                .min()
            {
                ranked.push(Candidate::new(rank, self.id(&doc)?.to_owned(), text, &q));
            }
        }
        // Only expand a miss (or metadata-only result). A common fuzzy term
        // must never turn a valid literal result into a database fallback.
        if ranked.iter().all(|hit| hit.rank == Rank::Metadata) {
            let ids = self.approximate_names(library, &variants, MAX_HITS - ranked.len())?;
            ranked.retain(|hit| !ids.contains(&hit.id));
            ranked.extend(ids.into_iter().map(Candidate::approximate));
        }
        Ok(Some(order(ranked)))
    }

    fn approximate_names(
        &self,
        library: &str,
        variants: &[&str],
        limit: usize,
    ) -> Result<BTreeSet<String>, Error> {
        let alternatives: Vec<Box<dyn Query>> = variants
            .iter()
            .filter(|v| allows_typo(v))
            .map(|v| {
                let term = Term::from_field_text(self.fields.spelling, v);
                Box::new(FuzzyTermQuery::new(term, 1, true)) as Box<dyn Query>
            })
            .collect();
        let mut ids = BTreeSet::new();
        if alternatives.is_empty() || limit == 0 {
            return Ok(ids);
        }
        let query = Box::new(BooleanQuery::union(alternatives));
        if let Some(hits) = self.hits(library, query, limit)? {
            for addr in hits {
                let doc: TantivyDocument = self.searcher.doc(addr)?;
                ids.insert(self.id(&doc)?.to_owned());
            }
        }
        Ok(ids)
    }

    fn id<'a>(&self, doc: &'a TantivyDocument) -> Result<&'a str, Error> {
        doc.get_first(self.fields.id)
            .and_then(|v| v.as_str())
            .ok_or_else(|| "missing id".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: usize, library: &str, title: &str, other: &str) -> Change {
        Change {
            seq: id as i64,
            id: id.to_string(),
            library: library.to_owned(),
            title: title.to_owned(),
            series: String::new(),
            external: format!("tt{id:06}"),
            other: other.to_owned(),
        }
    }

    #[test]
    fn fuzzy_names_respect_library_priority_and_deletion() -> Result<(), Error> {
        let dir = tempfile::tempdir()?;
        let mut show = item(4, "a", "Arrival", "arirval");
        show.series = "First Contact".into();
        let engine = Engine::open(dir.path())?.apply(vec![
            item(1, "a", "Planet", "arirval"),
            item(2, "b", "Arrival", ""),
            item(3, "a", "Arrived", ""),
            show,
        ])?;
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.find("a", "arirval")?.unwrap(), ["4", "1"]);
        assert_eq!(snapshot.find("b", "arirval")?.unwrap(), ["2"]);
        assert_eq!(snapshot.find("a", "first contct")?.unwrap(), ["4"]);
        assert_eq!(snapshot.find("a", "arrive")?.unwrap(), ["3"]);
        assert!(snapshot.find("a", "arrxxal")?.unwrap().is_empty());
        assert!(snapshot.find("a", "tt000009")?.unwrap().is_empty());
        let engine = engine.apply(vec![item(4, "", "", "")])?;
        assert_eq!(engine.snapshot().find("a", "arirval")?.unwrap(), ["1"]);
        Ok(())
    }

    #[test]
    fn excessive_fuzzy_matches_preserve_literal_metadata() -> Result<(), Error> {
        let dir = tempfile::tempdir()?;
        let mut changes = vec![item(1, "a", "Planet", "arirval")];
        changes.extend((2..=MAX_HITS + 1).map(|id| item(id, "a", "Arrival", "")));
        let engine = Engine::open(dir.path())?.apply(changes)?;
        assert_eq!(engine.snapshot().find("a", "arirval")?.unwrap(), ["1"]);
        Ok(())
    }

    #[test]
    fn prioritizes_related_titles_without_overriding_literal_queries() -> Result<(), Error> {
        let dir = tempfile::tempdir()?;
        let changes = [
            "星河奇遇",
            "漫游星河：预告片",
            "漫游星河",
            "星河",
            "漫游日志",
            "manyou travel",
        ]
        .into_iter()
        .enumerate()
        .map(|(id, title)| item(id, "a", title, ""))
        .collect();
        let engine = Engine::open(dir.path())?.apply(changes)?;
        let index = engine.snapshot();
        assert_eq!(index.find("a", "星河")?.unwrap(), ["3", "2", "0", "1"]);
        assert_eq!(index.find("a", "漫游星河：预告片")?.unwrap(), ["1"]);
        assert_eq!(index.find("a", "manyou")?.unwrap(), ["5", "2", "4", "1"]);
        Ok(())
    }

    #[test]
    fn pinyin_beats_partial_initials_but_not_exact_initials() -> Result<(), Error> {
        let dir = tempfile::tempdir()?;
        let engine = Engine::open(dir.path())?.apply(vec![
            item(1, "a", "山河安宁故事", ""),
            item(2, "a", "上海滩", ""),
            item(3, "a", "山河安宁歌", ""),
        ])?;
        let index = engine.snapshot();
        assert_eq!(index.find("a", "shang")?.unwrap(), ["3", "2", "1"]);
        Ok(())
    }
}
