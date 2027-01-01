//! The names of a joined Pattern's pieces after any command that changes them: its skips, count or
//! spacing, a parameter, or the size of what it copies.
//!
//! [`Session::settle_pattern_names`] compares the pieces a command left with those before it and
//! lets each keep its name ([`solidcraft_doc::pattern_with_names_followed`]). Every command ends
//! there, so it doesn't matter which one made the change.
//!
//! A cut's new piece is numbered past the names of later copies ([`Session::number_pieces_past_copies`]).
//!
//! The copies' own numbers, which name their faces and edges, are kept there too
//! ([`Session::keep_copy_places`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use solidcraft_doc::{Document, Feature, FeatureKind, Model, ModelState, PatternPieces};

use crate::Session;

/// A joined Pattern as its names were last settled: the design and the model just before and just
/// after it, and its pieces once they were asked for. A Pattern opened suppressed or past
/// the marker has only its saved pieces, without the old model.
#[derive(Clone)]
pub(crate) struct NotedPattern {
    doc: Arc<Document>,
    states: Option<(Arc<ModelState>, Arc<ModelState>)>,
    pieces: Option<Arc<PatternPieces>>,
}

pub(crate) type NotedPatterns = BTreeMap<u64, NotedPattern>;

impl NotedPattern {
    fn pieces(&self, id: u64) -> Option<Arc<PatternPieces>> {
        self.pieces.clone().or_else(|| {
            let (before, after) = self.states.as_ref()?;
            solidcraft_doc::pattern_pieces(&self.doc, before, after, id).map(Arc::new)
        })
    }

    fn same_build(&self, other: &Self) -> bool {
        matches!((&self.states, &other.states), (Some((_, a)), Some((_, b))) if Arc::ptr_eq(a, b))
    }
}

impl Session {
    /// Whether the model is that of the design, with no edit or drag frame waiting.
    fn patterns_are_built(&self) -> bool {
        !self.model.is_stale() && !self.deferred_dirty && !self.sketch_finish_pending && !self.live_drag
    }

    /// Pattern `id` as it is built now.
    fn built_pattern(&self, id: u64) -> Option<NotedPattern> {
        let r = self.model.result(id).filter(|r| r.error.is_none() && !r.skipped && !r.stale && !r.is_unkept())?;
        Some(NotedPattern { doc: self.doc.clone(), states: Some((self.model.state_before(id), r.state.clone())), pieces: None })
    }

    /// Note each joined Pattern as it is now, before a command changes it.
    pub(crate) fn note_pattern_pieces(&mut self) {
        if !self.patterns_are_built() {
            return;
        }
        let ids: Vec<u64> = self.doc.features.iter().filter(|f| solidcraft_doc::names_follow_copies(f)).map(|f| f.id).collect();
        self.noted_patterns.retain(|id, _| ids.contains(id));
        for id in ids {
            let Some(mut now) = self.built_pattern(id) else {
                if let Some(pieces) = self.doc.feature(id).and_then(|f| f.inactive_pattern_pieces.clone()) {
                    self.noted_patterns.entry(id).or_insert_with(|| NotedPattern { doc: self.doc.clone(), states: None, pieces: Some(pieces) });
                }
                continue;
            };
            if let Some(noted) = self.noted_patterns.get(&id).filter(|noted| noted.same_build(&now)) {
                now.pieces.clone_from(&noted.pieces);
            }
            self.noted_patterns.insert(id, now);
        }
    }

    /// Note the Patterns anew: the design was replaced together with its names.
    pub(crate) fn renote_patterns(&mut self) {
        self.noted_patterns.clear();
        self.note_pattern_pieces();
    }

    pub(crate) fn forget_noted_pattern(&mut self, id: u64) {
        self.noted_patterns.remove(&id);
    }

    /// Take what `of`, the session this is a trial of, noted.
    pub(crate) fn take_noted_patterns(&mut self, of: &Session) {
        self.noted_patterns.clone_from(&of.noted_patterns);
    }

    /// Let the pieces of Pattern `id` keep the names they had when it was noted. Whether any name
    /// changed: the design must be evaluated then.
    pub(crate) fn follow_pattern_names(&mut self, id: u64) -> bool {
        let Some(noted) = self.noted_patterns.get(&id) else { return false };
        let Some(mut now) = self.built_pattern(id) else {
            // The names alone don't say which copies were joined when they were pinned. Keep
            // that layout across save, reopen and undo, without running the hidden steps.
            if self.model.result(id).is_some_and(|r| r.skipped)
                && let Some(f) = self.doc.feature(id)
                && f.inactive_pattern_pieces.is_none()
                && solidcraft_doc::names_follow_copies(f)
                && let Some(pieces) = noted.pieces(id)
                && let Some(f) = self.doc_mut().feature_mut(id)
            {
                f.inactive_pattern_pieces = Some(pieces);
            }
            return false;
        };
        if now.same_build(noted) {
            return false;
        }
        let (Some(old), Some(f)) = (noted.doc.feature(id), self.doc.feature(id)) else { return false };
        // Names given with the edit stay as they were given.
        let given = old.requested_body_names != f.requested_body_names;
        let named = match (noted.pieces(id), now.pieces(id)) {
            (Some(was), Some(pieces)) if !given => {
                let named = solidcraft_doc::pattern_with_names_followed(&self.doc, id, old, &was, &pieces);
                now.pieces = Some(pieces);
                named
            }
            _ => None,
        };
        self.noted_patterns.insert(id, now);
        if named.is_none() && f.inactive_pattern_pieces.is_none() {
            return false;
        }
        let Some(f) = self.doc_mut().feature_mut(id) else { return false };
        let changed = named.is_some();
        if let Some(named) = named {
            *f = named;
        }
        f.inactive_pattern_pieces = None;
        changed
    }

    /// After a command: let the pieces of every joined Pattern it changed keep their names, and with
    /// them the later steps on them.
    pub(crate) fn settle_pattern_names(&mut self) {
        if !self.patterns_are_built() {
            return;
        }
        self.keep_copy_places();
        // A saved layout can outlive its note, for example when a feature is
        // replaced. Discard it on settlement only. Opening just reads the notes.
        let stale: Vec<_> = self
            .doc
            .features
            .iter()
            .filter(|f| f.inactive_pattern_pieces.is_some() && (!solidcraft_doc::names_follow_copies(f) || self.built_pattern(f.id).is_some()))
            .map(|f| f.id)
            .collect();
        for id in stale {
            if let Some(f) = self.doc_mut().feature_mut(id) {
                f.inactive_pattern_pieces = None;
            }
        }
        if self.noted_patterns.is_empty() {
            return;
        }
        // In timeline order: a Pattern can copy a piece of an earlier one.
        let ids: Vec<u64> = self.doc.features.iter().map(|f| f.id).filter(|id| self.noted_patterns.contains_key(id)).collect();
        for id in ids {
            if self.follow_pattern_names(id) {
                self.refresh();
            }
        }
        self.note_pattern_pieces();
    }

    /// Number the pieces a cut left anew past the names stored for the copies a later Pattern or Mirror
    /// of features makes (#39993). A cut that started to leave another loose block in `Plate` called it
    /// `Plate (2)`, as the first copy of the plate was, and the copy lost its name. A piece that was
    /// away while the copy took the name stored for it is a new one too. Any other stored name stays:
    /// in a saved design each body has the name stored for it, so none changes as it opens.
    pub(crate) fn number_pieces_past_copies(&mut self) {
        let copies = |f: &Feature| match &f.kind {
            FeatureKind::Pattern { features, .. } | FeatureKind::Mirror { features, .. } => !features.is_empty(),
            _ => false,
        };
        // The last feature that stores each name for a copy.
        let mut later: HashMap<&str, usize> = HashMap::new();
        for (i, f) in self.doc.features.iter().enumerate().filter(|(_, f)| copies(f)) {
            later.extend(f.body_names.iter().map(|name| (name.trim(), i)).filter(|(name, _)| !name.is_empty()));
        }
        let Some(last) = later.values().max().copied() else { return };
        // Whether the copy that `name` is stored for is there under another name.
        let lost = |name: &str, copy: usize| {
            let Some(f) = self.doc.features.get(copy) else { return false };
            let Some(r) = self.model.result(f.id).filter(|r| r.error.is_none() && !r.skipped && !r.stale && !r.is_unkept()) else { return false };
            let made = || r.state.bodies.iter().filter(|b| b.feature == f.id && !b.kept_removed);
            !made().any(|b| b.name == name) && made().any(|b| !f.body_names.contains(&b.name))
        };
        // A body kept as it was saved hides the pieces of the rebuilt one by their names (#44285).
        let kept = crate::cmd::kept_body::kept_as_saved(&self.doc).iter().filter_map(|k| self.doc.feature_index(k.base)).max();
        let mut taken: Option<HashSet<String>> = None;
        let mut numbered: Vec<(u64, Vec<String>)> = Vec::new();
        for (i, f) in self
            .doc
            .features
            .iter()
            .enumerate()
            .take(last)
            .filter(|(i, f)| kept.is_none_or(|base| *i >= base) && solidcraft_doc::names_pieces_by_size(f))
        {
            let Some(r) = self.model.result(f.id).filter(|r| r.error.is_none() && !r.skipped && !r.stale && !r.is_unkept()) else { continue };
            // Looked through when the names were last stored.
            let before = self.made_bodies.get(&f.id);
            if before.is_some_and(|(state, ..)| std::ptr::eq(std::sync::Weak::as_ptr(state), Arc::as_ptr(&r.state))) {
                continue;
            }
            let made: Vec<_> = r.state.bodies.iter().filter(|b| b.feature == f.id && !b.kept_removed).collect();
            let mut names = f.body_names.clone();
            for (k, piece) in made.iter().enumerate() {
                let Some(parent) = &piece.split_from else { continue };
                let Some(copy) = later.get(piece.name.as_str()).copied().filter(|copy| *copy > i) else { continue };
                let stored = f.body_names.get(k).is_some_and(|name| !name.trim().is_empty());
                // Of a design just opened nothing says whether the piece is new.
                let was_there = before.map(|(_, made, _)| made.contains(&piece.name));
                if was_there == Some(true) || ((stored || was_there.is_none()) && !lost(&piece.name, copy)) {
                    continue;
                }
                let taken = taken.get_or_insert_with(|| {
                    let bodies = self.model.results.iter().flat_map(|r| r.state.bodies.iter().map(|b| b.name.clone()));
                    bodies.chain(self.doc.features.iter().flat_map(|f| f.body_names.iter().cloned())).collect()
                });
                let Some(name) = (1..=taken.len().saturating_add(1)).map(|n| format!("{parent} ({n})")).find(|name| !taken.contains(name)) else {
                    continue;
                };
                taken.insert(name.clone());
                names.extend(made.iter().take(k.saturating_add(1)).skip(names.len()).map(|b| b.name.clone()));
                if let Some(stored) = names.get_mut(k) {
                    *stored = name;
                }
            }
            if names != f.body_names {
                numbered.push((f.id, names));
            }
        }
        if numbered.is_empty() {
            return;
        }
        for (id, names) in numbered {
            if let Some(f) = self.doc_mut().feature_mut(id) {
                f.body_names = names;
            }
        }
        // Later steps find their bodies under other names now, unlike after the names are stored.
        self.refresh();
    }

    /// Store where each Pattern and Mirror of features lays out its copies now, so that every copy
    /// keeps its number, and with it the names of its faces and edges, when a count changes later
    /// (#39109, `Feature::copy_places`).
    pub(crate) fn keep_copy_places(&mut self) {
        let places = places_to_keep(&self.doc, &self.model);
        if !places.is_empty() {
            let keep = self.model.pinned_prefix(&self.doc, &[]);
            self.forget_document_caches();
            store_places(&mut self.doc, &mut self.model, places, keep);
        }
    }
}

/// The grids each Pattern and Mirror of features has to keep now, by its id.
type CopyPlaces = Vec<(u64, Vec<Vec<solidcraft_doc::CopyLevel>>)>;

/// The places [`Session::keep_copy_places`] has to store: none while the model isn't that of
/// `doc`, or only shows it.
pub(crate) fn places_to_keep(doc: &Document, model: &Model) -> CopyPlaces {
    if model.is_stale() || model.has_unkept() || model.is_shown_only() {
        return Vec::new();
    }
    solidcraft_doc::copy_places_to_keep(doc, model)
}

/// Store `places` in `doc`. The copies have these numbers already, so no fingerprint changes and
/// nothing is evaluated.
pub(crate) fn store_places(doc: &mut Arc<Document>, model: &mut Model, places: CopyPlaces, keep: usize) {
    let changed = Arc::make_mut(doc);
    for (id, places) in places {
        if let Some(f) = changed.feature_mut(id) {
            f.copy_places = places;
        }
    }
    model.refingerprint_shared(doc, keep);
}
