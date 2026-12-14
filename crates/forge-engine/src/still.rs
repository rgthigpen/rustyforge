//! What is worked out only once while nothing can change.
//!
//! Finding out what a player can do looks at every card on the table for each of them, and a table can have hundreds
//! of tokens. All of that happens within one function that borrows the game, so the game stays as it is until that
//! function returns, and what was found out about a card in between stays true. [`Game::at_rest`] is how such a
//! function says so. Nothing that is kept here outlives it, so nothing here can be out of date.

use std::cell::{OnceCell, RefCell};
use std::ops::Deref;
use std::sync::Arc;

use crate::rules::Static;
use crate::state::{CardId, Combat, Ctx, Game, Obj, Snap};

/// Empty unless something is being worked out.
#[derive(Default)]
pub(crate) struct Still(RefCell<Option<Notes>>);

#[derive(Default)]
struct Notes {
    /// By the number of the card, and with what is attached to it.
    snaps: Vec<Option<Arc<Snap>>>,
    attached: Option<Vec<Vec<CardId>>>,
    places: Option<Vec<Places>>,
    laws: Option<Arc<Laws>>,
    /// The cards with an ability that lets somebody play cards, and those with one that gives spells something.
    sources: [Option<Arc<Vec<CardId>>>; 2],
    /// Whether it can block at all.
    blocks: Vec<Option<bool>>,
}

/// Where a card is in the combat: the attacks that it makes, those that it blocks, and whether it blocked one that has
/// ended. Each with the object that does it, as the card can have moved since.
#[derive(Clone, Default)]
struct Places {
    attacks: Vec<(Obj, usize)>,
    blocks: Vec<(Obj, usize)>,
    blocked: Vec<Obj>,
}

/// What a rule of this card is judged by. It stands for a [`Ctx`] and is only worked out once something looks at it, as
/// most rules turn out to be of another kind before that, and it takes a copy of the card.
pub(crate) struct Host<'a> {
    game: &'a Game,
    id: CardId,
    ctx: OnceCell<Ctx>,
}

impl<'a> Host<'a> {
    pub(crate) fn new(game: &'a Game, id: CardId) -> Self {
        Self { game, id, ctx: OnceCell::new() }
    }
}

impl Deref for Host<'_> {
    type Target = Ctx;

    fn deref(&self) -> &Ctx {
        self.ctx.get_or_init(|| self.game.ctx(self.id))
    }
}

/// The rules that cards make, from those that can have any effect where they are.
#[derive(Default)]
pub(crate) struct Laws {
    /// In the order of the cards, and of the abilities of each.
    pub all: Vec<(CardId, Arc<Static>)>,
    /// Each ability once, as equal tokens share theirs.
    pub kinds: Vec<Arc<Static>>,
}

impl Clone for Still {
    /// The copy of a game can change while this one cannot.
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for Still {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Still")
    }
}

/// Forgets everything, also if there was a panic in between.
struct Until<'a>(&'a Still);

impl Drop for Until<'_> {
    fn drop(&mut self) {
        *self.0.0.borrow_mut() = None;
    }
}

impl Game {
    /// Works something out that looks at many cards many times.
    pub(crate) fn at_rest<T>(&self, work: impl FnOnce(&Self) -> T) -> T {
        let first = self.still.0.borrow().is_none();
        let _until = first.then(|| {
            let (snaps, blocks) = (vec![None; self.cards.len()], vec![None; self.cards.len()]);
            *self.still.0.borrow_mut() = Some(Notes { snaps, blocks, ..Notes::default() });
            Until(&self.still)
        });
        work(self)
    }

    /// The snapshot of this card, if something is being worked out. `make` is only asked the first time.
    pub(crate) fn kept_snap(&self, id: CardId, make: impl FnOnce() -> Arc<Snap>) -> Arc<Snap> {
        self.kept_look(id).unwrap_or_else(|| {
            let snap = make();
            if let Some(notes) = &mut *self.still.0.borrow_mut() {
                notes.snaps[id.0 as usize] = Some(Arc::clone(&snap));
            }
            snap
        })
    }

    /// The snapshot of this card if there is one already.
    pub(crate) fn kept_look(&self, id: CardId) -> Option<Arc<Snap>> {
        self.still.0.borrow().as_ref().and_then(|notes| notes.snaps[id.0 as usize].clone())
    }

    /// What is attached to this card, if something is being worked out.
    pub(crate) fn kept_attached(&self, id: CardId) -> Option<Vec<CardId>> {
        let mut still = self.still.0.borrow_mut();
        let all = still.as_mut()?.attached.get_or_insert_with(|| {
            let mut all = vec![Vec::new(); self.cards.len()];
            for &a in &self.battlefield {
                if let Some(host) = self.card(a).attached_to {
                    all[host.0 as usize].push(a);
                }
            }
            all
        });
        Some(all[id.0 as usize].clone())
    }

    /// See `Game::places_in_combat`.
    pub(crate) fn kept_places(&self, combat: &Combat, o: Obj) -> Option<(Vec<usize>, Vec<usize>, bool)> {
        let mut still = self.still.0.borrow_mut();
        let all = still.as_mut()?.places.get_or_insert_with(|| {
            let mut all = vec![Places::default(); self.cards.len()];
            for (i, a) in combat.attacks.iter().enumerate() {
                all[a.attacker.id.0 as usize].attacks.push((a.attacker, i));
                for b in &a.blockers {
                    all[b.id.0 as usize].blocks.push((*b, i));
                }
            }
            for b in combat.removed.iter().flat_map(|a| &a.blockers) {
                all[b.id.0 as usize].blocked.push(*b);
            }
            all
        });
        let place = &all[o.id.0 as usize];
        let of = |list: &[(Obj, usize)]| list.iter().filter(|(x, _)| *x == o).map(|(_, i)| *i).collect();
        Some((of(&place.attacks), of(&place.blocks), place.blocked.contains(&o)))
    }

    pub(crate) fn kept_laws(&self, make: impl FnOnce() -> Laws) -> Option<Arc<Laws>> {
        match &*self.still.0.borrow() {
            None => return None,
            Some(Notes { laws: Some(laws), .. }) => return Some(Arc::clone(laws)),
            Some(_) => {}
        }
        let laws = Arc::new(make());
        if let Some(notes) = &mut *self.still.0.borrow_mut() {
            notes.laws = Some(Arc::clone(&laws));
        }
        Some(laws)
    }

    /// The cards that `make` finds, in its order. `which` is the place of that question in `Notes::sources`.
    pub(crate) fn kept_sources(&self, which: usize, make: impl FnOnce() -> Vec<CardId>) -> Arc<Vec<CardId>> {
        if let Some(Notes { sources, .. }) = &*self.still.0.borrow()
            && let Some(known) = &sources[which]
        {
            return Arc::clone(known);
        }
        let sources = Arc::new(make());
        if let Some(notes) = &mut *self.still.0.borrow_mut() {
            notes.sources[which] = Some(Arc::clone(&sources));
        }
        sources
    }

    pub(crate) fn kept_blocks(&self, id: CardId, make: impl FnOnce() -> bool) -> bool {
        let i = id.0 as usize;
        let known = self.still.0.borrow().as_ref().and_then(|notes| notes.blocks[i]);
        known.unwrap_or_else(|| {
            let blocks = make();
            if let Some(notes) = &mut *self.still.0.borrow_mut() {
                notes.blocks[i] = Some(blocks);
            }
            blocks
        })
    }
}
