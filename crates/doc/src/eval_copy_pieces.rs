//! Which copy, or which loose piece of a copy, each stored name of a Pattern or Mirror of features
//! is for ([`Feature::copy_pieces`], #39993).
//!
//! The names are stored one after another. Once a copied cut leaves another piece of each copy, the
//! places in that list are other bodies'. So each name is stored with the feature that made the body
//! copied, the number of the copy and, for a copy in pieces, a face that of its pieces only this one
//! has. The first of a copy's pieces there is the one that has the copy's name: which piece that is
//! goes by the order of the face names (`lineage::order_lumps`), where a new piece can come first
//! (`F10:+x` before `F2:+x`).

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use super::{BodyNames, Feature, FeatureKind, ModelState, name_made_bodies};
use crate::lineage::Operand;
use crate::naming::{NamingOrigin, strip_piece};
use crate::{CopyPiece, FeatureId};

/// The feature that made the body copied, and the number of the copy.
type CopyOf = (FeatureId, usize);

/// A body the feature made.
struct Made {
    /// Its place among the model's bodies.
    at: usize,
    of: CopyOf,
    /// Whether a cut split it off.
    loose: bool,
    /// For a copy in pieces, a face that of its pieces only this one has.
    face: String,
    /// Whether it has a whole face of the body copied that of the pieces only this one has.
    own: bool,
    /// The place of its name among the stored ones.
    slot: Option<usize>,
}

/// The bodies of a copy in pieces (places in the list of [`Made`]) that have each face, by the face's
/// name and by that of the whole face it is a piece of.
type Holders = BTreeMap<CopyOf, HashMap<String, Vec<usize>>>;

/// Whether the names of `f`'s copies are stored with what they are copies of. A Join's pieces are
/// followed by the copies in them (`pattern_pieces`), and a template names its copies itself.
fn records(f: &Feature) -> bool {
    match &f.kind {
        FeatureKind::Pattern { features, bodies, join: false, body_name_template: None, .. } => !features.is_empty() && bodies.is_empty(),
        FeatureKind::Mirror { features, bodies, .. } => !features.is_empty() && bodies.is_empty(),
        _ => false,
    }
}

/// Gives the bodies `f` just made the names stored for them, and notes what each is, for the session
/// to store. Nothing until a copied cut first splits one. Runs once the pieces of each body are in
/// their order.
pub(super) fn settle(st: &mut ModelState, f: &Feature, origin: &Arc<NamingOrigin>) {
    st.copy_pieces.remove(&f.id);
    if !records(f) || f.shell_piece_order {
        return;
    }
    let stored = f.stored_copy_pieces();
    let Some(mut made) = made_bodies(st, f, origin) else { return };
    if stored.is_empty() && !made.iter().any(|body| body.loose) {
        return;
    }
    let holders = tell_pieces(st, origin, &mut made);
    let whole = if stored.is_empty() { stored_whole(f, &made) } else { Vec::new() };
    let stored = if stored.is_empty() { &whole } else { stored };
    if !stored.is_empty() {
        find_stored(&mut made, &holders, stored);
        keep_first(st, &mut made);
        give_names(st, f, &made);
    }
    st.copy_pieces.insert(f.id, made.into_iter().map(|body| CopyPiece(body.of.0, body.of.1, body.face)).collect());
}

/// The bodies `f` made, in the model's order. `None` where a copied join kept a piece apart: that one
/// has its name from `split_names`.
fn made_bodies(st: &ModelState, f: &Feature, origin: &NamingOrigin) -> Option<Vec<Made>> {
    let maker = |name: &str| origin.before.body(name).map_or(FeatureId::DANGLING, |b| FeatureId(b.feature));
    let mut made = Vec::new();
    for (at, body) in st.bodies.iter().enumerate().filter(|(_, b)| b.feature == f.id && !b.kept_removed) {
        if body.separated_from.as_ref().is_some_and(|(_, join)| *join == f.id) {
            return None;
        }
        let of = body.lineage().and_then(|lineage| {
            lineage.own_sources().into_iter().find_map(|operand| match operand {
                Operand::CopiedTool { feature, instance, .. } => Some((FeatureId(*feature), *instance)),
                Operand::Copy { body, instance } => Some((maker(body), *instance)),
                Operand::Body(name) => Some((maker(name), 0)),
                _ => None,
            })
        });
        let of = of.unwrap_or((FeatureId::DANGLING, 0));
        made.push(Made { at, of, loose: body.split_from.is_some(), face: String::new(), own: false, slot: None });
    }
    Some(made)
}

/// What the names of `f` are for where they were stored before a cut split any copy: each is that of a
/// copy. Nothing where there are more or fewer of them than copies.
fn stored_whole(f: &Feature, made: &[Made]) -> Vec<CopyPiece> {
    let mut copies: Vec<CopyOf> = Vec::new();
    for body in made {
        if !copies.contains(&body.of) {
            copies.push(body.of);
        }
    }
    if copies.len() != f.body_names.len() || f.pattern_names_by_place {
        return Vec::new();
    }
    copies.into_iter().map(|(source, instance)| CopyPiece(source, instance, String::new())).collect()
}

/// Gives each piece of a copy in pieces a face that tells it from the others: a whole face, or else
/// a piece of one. A face made by another feature than the one copied comes first: it is that of
/// the cut that left the piece. Only copies in pieces have their faces named.
fn tell_pieces(st: &ModelState, origin: &Arc<NamingOrigin>, made: &mut [Made]) -> Holders {
    let mut holders: Holders = made.iter().filter(|body| body.loose).map(|body| (body.of, HashMap::new())).collect();
    for (k, body) in made.iter().enumerate() {
        let (Some(of_copy), Some(b)) = (holders.get_mut(&body.of), st.bodies.get(body.at)) else { continue };
        for name in crate::lineage::named_faces(b, origin).iter().filter(|name| !name.is_empty()) {
            for name in [name.as_str(), strip_piece(name)] {
                let with: &mut Vec<usize> = of_copy.entry(name.to_string()).or_default();
                if with.last() != Some(&k) {
                    with.push(k);
                }
            }
        }
    }
    for ((source, _), of_copy) in &holders {
        let copied = format!("F{}:", source.0);
        let mut least: BTreeMap<usize, (bool, bool, &String)> = BTreeMap::new();
        for (name, with) in of_copy {
            let [k] = with.as_slice() else { continue };
            let rank = (strip_piece(name) != name, name.starts_with(&copied), name);
            least.entry(*k).and_modify(|best| *best = rank.min(*best)).or_insert(rank);
        }
        for (k, (.., name)) in least {
            if let Some(body) = made.get_mut(k) {
                body.face.clone_from(name);
            }
        }
        for (name, with) in of_copy {
            let [k] = with.as_slice() else { continue };
            if name.starts_with(&copied)
                && strip_piece(name) == name
                && let Some(body) = made.get_mut(*k)
            {
                body.own = true;
            }
        }
    }
    holders
}

/// Finds the place among `stored` of each body's name.
fn find_stored(made: &mut [Made], holders: &Holders, stored: &[CopyPiece]) {
    let mut whole: Vec<(usize, CopyOf)> = Vec::new();
    let mut waiting: Vec<(usize, CopyOf, &str)> = Vec::new();
    for (place, CopyPiece(source, instance, face)) in stored.iter().enumerate() {
        let of = (*source, *instance);
        if face.is_empty() {
            whole.push((place, of));
            continue;
        }
        let with = holders.get(&of).and_then(|of_copy| of_copy.get(face));
        let free = |k: &&usize| made.get(**k).is_some_and(|body| body.slot.is_none());
        match with.and_then(|with| with.iter().find(free)).copied().and_then(|k| made.get_mut(k)) {
            Some(body) => {
                body.slot = Some(place);
                body.face.clone_from(face);
            }
            None => waiting.push((place, of, face)),
        }
    }
    // The name of a copy that was in one piece goes to the piece that has the copy's name now, unless
    // only another one has sides of the body copied: a block cut out of a plate has none.
    for (place, of) in whole {
        name_copy(made, of, place);
    }
    // An outline drawn anew has other curves, and the faces cut by it other names: a piece with another
    // face of the same feature is the one. A copy in one piece again has the name of its first piece.
    let maker = |face: &str| face.split(':').next().unwrap_or_default().to_string();
    let mut left: BTreeMap<(CopyOf, String), VecDeque<usize>> = BTreeMap::new();
    for (place, of, face) in waiting {
        if let Some(body) = made.iter_mut().find(|body| body.of == of && body.slot.is_none() && !holders.contains_key(&of)) {
            body.slot = Some(place);
            continue;
        }
        left.entry((of, maker(face))).or_default().push_back(place);
    }
    for body in made.iter_mut().filter(|body| body.slot.is_none()) {
        body.slot = left.get_mut(&(body.of, maker(&body.face))).and_then(VecDeque::pop_front);
    }
    // The first piece has no such face once the cut that made it is gone.
    let mut first: BTreeMap<CopyOf, usize> = BTreeMap::new();
    for (place, CopyPiece(source, instance, _)) in stored.iter().enumerate() {
        first.entry((*source, *instance)).or_insert(place);
    }
    for (of, place) in first {
        if !made.iter().any(|body| body.slot == Some(place)) {
            name_copy(made, of, place);
        }
    }
}

/// Gives the name at `place`, that of copy `of`, to the piece without one that the copy is: the one the
/// others were split off, unless only another has sides of the body copied.
fn name_copy(made: &mut [Made], of: CopyOf, place: usize) {
    let free = made.iter_mut().filter(|body| body.of == of && body.slot.is_none());
    if let Some(body) = free.min_by_key(|body| (!body.own, body.loose)) {
        body.slot = Some(place);
    }
}

/// Of the pieces of each copy, makes the one whose name is stored first the copy, which the others were
/// split off, and puts it in the place of the one that was.
fn keep_first(st: &mut ModelState, made: &mut [Made]) {
    let mut first: BTreeMap<CopyOf, (usize, usize)> = BTreeMap::new();
    for (k, body) in made.iter().enumerate() {
        if let Some(slot) = body.slot {
            first.entry(body.of).and_modify(|least| *least = (slot, k).min(*least)).or_insert((slot, k));
        }
    }
    for (of, (_, k)) in first {
        // A feature that makes several bodies has several copies of one number: theirs stay.
        let mut copies = made.iter().enumerate().filter(|(_, body)| body.of == of && !body.loose).map(|(k, _)| k);
        let (Some(was), None) = (copies.next(), copies.next()) else { continue };
        let Some(name) = made.get(k).filter(|body| body.loose).and_then(|body| st.bodies.get(body.at)).map(|b| b.name.clone()) else { continue };
        for (j, body) in made.iter_mut().enumerate().filter(|(_, body)| body.of == of) {
            body.loose = j != k;
            if let Some(b) = st.bodies.get_mut(body.at) {
                b.split_from = body.loose.then(|| name.clone());
            }
        }
        let (Some(a), Some(b)) = (made.get(was).map(|body| body.at), made.get(k).map(|body| body.at)) else { continue };
        st.bodies.swap(a, b);
        made.swap(was, k);
        for (k, at) in [(was, a), (k, b)] {
            if let Some(body) = made.get_mut(k) {
                body.at = at;
            }
        }
    }
}

/// Gives each body the name stored for it. A body that has none gets a number no stored name has, so
/// a body that is away for now finds its name free when it is back.
fn give_names(st: &mut ModelState, f: &Feature, made: &[Made]) {
    let places: BTreeSet<usize> = made.iter().map(|body| body.at).collect();
    let others = st.bodies.iter().enumerate().filter(|(at, _)| !places.contains(at)).map(|(_, b)| b.name.clone());
    let mut names = BodyNames { taken: others.collect(), next: HashMap::new() };
    let stored = |body: &Made| body.slot.and_then(|slot| f.body_names.get(slot)).map(|name| name.trim()).filter(|name| !name.is_empty());
    let given: Vec<Option<String>> =
        made.iter().map(|body| stored(body).filter(|name| names.taken.insert(name.to_string())).map(str::to_string)).collect();
    names.taken.extend(f.body_names.iter().map(|name| name.trim().to_string()));
    let bodies: Vec<(String, Option<String>)> =
        made.iter().filter_map(|body| st.bodies.get(body.at)).map(|b| (b.name.clone(), b.split_from.clone())).collect();
    name_made_bodies(st, f, &bodies, given, names);
}
