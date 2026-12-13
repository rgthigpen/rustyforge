//! Protection, hexproof from something, landwalk and "prevent all damage" lines.
//!
//! Java writes these out as several static abilities and replacement effects each, in
//! `CardFactoryUtil.addStaticAbility` and `addReplacementEffect`. All of them are about the card
//! that has them, so here they are asked of that card only.

use std::sync::Arc;

use forge_cards::mana::Colors;

use crate::filters::Fact;
use crate::lower::{Lower, Lowered};
use crate::rules::{CardRules, Filter, Gained, OfGiver, Prop, Static, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Snap, Target};

#[derive(Clone, Debug, PartialEq)]
pub enum Guard {
    /// Protection from everything if there is no filter.
    Protection {
        from: Option<Filter>,
        except: Option<Except>,
        /// The card that gives it, if that is where a colour or the like was chosen.
        giver: Option<CardId>,
        /// The exception only counts for what is attached already.
        except_attached: bool,
    },
    /// Opponents cannot target it with these.
    HexproofFrom(Filter),
    /// Cannot be blocked by a player who controls one of these.
    Landwalk { lands: Filter, name: String },
    /// No damage from this, to this or both.
    Prevent { by: bool, to: bool, combat: bool },
}

/// What can be attached in spite of protection.
#[derive(Clone, Debug, PartialEq)]
pub enum Except {
    These(Filter),
    /// The card that gives the protection, once that is known.
    Giver(Option<CardId>),
}

impl Lower<'_> {
    /// `Protection from red`, `Protection:Creature.nonHuman:non-Human creatures`
    pub(crate) fn protection(self, raw: &str, rules: &mut CardRules) -> Lowered<()> {
        let guard = if let Some(text) = raw.strip_prefix("Protection:") {
            // the one who controls what gives it
            let text = text.replace("ControlledBy Player.PlayerUID_HostCardControllerUID", "YouCtrl");
            let fields: Vec<_> = text.split(':').collect();
            // Java: `Protection.getProtectionValid`, which makes `ControlledBy Player.Opponent` of it
            let fields: Vec<_> =
                fields.into_iter().map(|f| if f == "Player.Opponent" { "Card.OppCtrl" } else { f }).collect();
            let given = match fields[0] {
                "Card.ColorsYouCtrl" => Some(OfGiver::ColorsYouCtrl),
                "Card.cmcNEChosenNumber,Emblem" => Some(OfGiver::NotChosenNumber),
                "Player.OpponentOf PlayerUID_ChosenPlayerUID" => Some(OfGiver::AgainstOpponentOf(None)),
                _ => None,
            };
            if given.is_none() && fields[0].starts_with("Player") {
                return Err(format!("keyword Protection from {}", fields[0]));
            }
            Guard::Protection {
                from: Some(match given {
                    Some(given) => self.filter_with("Card", Prop::Given(given))?,
                    None if fields[0] == "ChosenName" => self.filter("Card.NamedCard")?,
                    None => self.filter(fields[0])?,
                }),
                except: match fields.get(2) {
                    None => None,
                    Some(&"Card.CardUID_HostCardUID") => Some(Except::Giver(None)),
                    Some(f) => Some(Except::These(self.filter(f)?)),
                },
                giver: None,
                except_attached: fields.len() > 3,
            }
        } else {
            let from = match raw.strip_prefix("Protection from ") {
                Some("everything") => None,
                Some("each color") => Some(self.filter("Card.nonColorless")?),
                Some("NotCommanderColorID") => Some(self.filter_with("Card", Prop::Given(OfGiver::NotIdentity))?),
                Some("colorless") => Some(self.filter("Card.Colorless")?),
                Some(color) if Colors::from_name(color).is_some_and(|c| c.count() == 1) => Some(self.of_color(color)?),
                _ => return Err(format!("keyword {raw}")),
            };
            Guard::Protection { from, except: None, giver: None, except_attached: false }
        };
        rules.statics.push(Arc::new(Static::Guard(guard)));
        Ok(())
    }

    /// `details` is what comes after `Hexproof:`.
    pub(crate) fn hexproof_from(self, details: &str, rules: &mut CardRules) -> Lowered<()> {
        let mut fields = details.split(':');
        let kind = fields.next().unwrap_or_default();
        if fields.next().is_some_and(|text| text.contains("abilities")) {
            return Err(format!("keyword Hexproof from {kind}"));
        }
        let color = Colors::from_name(kind).is_some_and(|c| c.count() == 1);
        let from = match kind {
            "CardColors" => self.filter_with("Card", Prop::Given(OfGiver::CardColors))?,
            _ if color => self.of_color(kind)?,
            _ => self.filter(kind)?,
        };
        rules.statics.push(Arc::new(Static::Guard(Guard::HexproofFrom(from))));
        Ok(())
    }

    pub(crate) fn landwalk(self, details: &str, rules: &mut CardRules) -> Lowered<()> {
        if details == "YourBasic" {
            for land in ["Plains", "Island", "Swamp", "Mountain", "Forest"] {
                let lands = self.filter_with(land, Prop::Given(OfGiver::YourBasic(land.to_owned())))?;
                let name = format!("Landwalk:{land}");
                rules.statics.push(Arc::new(Static::Guard(Guard::Landwalk { lands, name })));
            }
            return Ok(());
        }
        let lands = self.filter(details.split(':').next().unwrap_or_default())?;
        rules.statics.push(Arc::new(Static::Guard(Guard::Landwalk { lands, name: format!("Landwalk:{details}") })));
        Ok(())
    }

    fn of_color(self, name: &str) -> Lowered<Filter> {
        let mut letters = name.chars();
        let first = letters.next().map(|c| c.to_ascii_uppercase());
        self.filter(&format!("Card.{}{}", first.unwrap_or_default(), letters.as_str()))
    }
}

/// `Prevent all combat damage that would be dealt by CARDNAME.`
pub(crate) fn prevention(text: &str) -> Option<Guard> {
    let (combat, rest) = match text.strip_prefix("Prevent all ")? {
        rest if rest.starts_with("combat ") => (true, &rest["combat ".len()..]),
        rest => (false, rest),
    };
    let (by, to) = match rest {
        "damage that would be dealt to and dealt by CARDNAME." => (true, true),
        "damage that would be dealt by CARDNAME." => (true, false),
        "damage that would be dealt to CARDNAME." => (false, true),
        _ => return None,
    };
    Some(Guard::Prevent { by, to, combat })
}

impl Gained {
    /// What protects a player that gets this.
    pub(crate) fn protections(&self) -> impl Iterator<Item = &Guard> {
        self.named.iter().flat_map(|n| &n.gain.statics).filter_map(|s| match &**s {
            Static::Guard(g @ Guard::Protection { .. }) => Some(g),
            _ => None,
        })
    }

    /// The same for the opponents of a player who is known by now.
    pub(crate) fn against_opponents_of(&self, p: PlayerId) -> Self {
        let mut own = self.clone();
        for s in own.named.iter_mut().flat_map(|n| &mut n.gain.statics) {
            if let Static::Guard(Guard::Protection { from: Some(f), .. }) = Arc::make_mut(s) {
                for (_, prop) in f.0.iter_mut().flat_map(|a| &mut a.props) {
                    if let Prop::Given(OfGiver::AgainstOpponentOf(who)) = prop {
                        *who = Some(p);
                    }
                }
            }
        }
        own
    }

    /// These abilities as `giver` gives them, if it matters who does.
    pub(crate) fn given_by(&self, giver: crate::state::Obj) -> Option<Self> {
        let gives =
            |g: &Self| g.activated.iter().any(|a| a.giver.is_some()) || g.triggers.iter().any(|t| t.giver.is_some());
        if gives(self) {
            let mut own = self.clone();
            for a in own.activated.iter_mut().filter(|a| a.giver.is_some()) {
                Arc::make_mut(a).given_by(giver);
            }
            for t in own.triggers.iter_mut().filter(|t| t.giver.is_some()) {
                Arc::make_mut(t).given_by(giver);
            }
            return Some(own.with_giver(giver.id).unwrap_or(own));
        }
        self.with_giver(giver.id)
    }

    fn with_giver(&self, giver: CardId) -> Option<Self> {
        let chosen = |p: &(bool, Prop)| match &p.1 {
            Prop::ChosenColor(_) | Prop::ChosenType | Prop::ChosenCard(_) | Prop::Given(_) => true,
            Prop::Fact(f) => matches!(f, Fact::Named),
            _ => false,
        };
        let wants = |s: &Arc<Static>| match &**s {
            Static::Guard(Guard::Protection { except: Some(Except::Giver(None)), .. }) => true,
            Static::Guard(Guard::Protection { from: Some(f), giver: None, .. }) => {
                f.0.iter().flat_map(|a| &a.props).any(chosen)
            }
            _ => false,
        };
        if !self.named.iter().any(|n| n.gain.statics.iter().any(wants)) {
            return None;
        }
        let mut own = self.clone();
        for s in own.named.iter_mut().flat_map(|n| &mut n.gain.statics).filter(|s| wants(s)) {
            if let Static::Guard(Guard::Protection { except, giver: by, .. }) = Arc::make_mut(s) {
                *by = Some(giver);
                if *except == Some(Except::Giver(None)) {
                    *except = Some(Except::Giver(Some(giver)));
                }
            }
        }
        Some(own)
    }
}

impl Game {
    /// Whether something that a player has is protection from this card, if `by` controls it.
    pub(crate) fn player_guarded_from(&self, p: PlayerId, source: &Snap, by: PlayerId) -> bool {
        let guards = &self.player(p).guards;
        if guards.is_empty() {
            return false;
        }
        let source = Snap { controller: by, ..source.clone() };
        guards.iter().any(|g| match g {
            Guard::Protection { from, giver, .. } => from.as_ref().is_none_or(|f| {
                let ctx = giver.map_or_else(|| Ctx { you: p, ..self.ctx(source.obj.id) }, |giver| self.ctx(giver));
                self.matches(f, &source, &ctx)
            }),
            _ => false,
        })
    }

    fn guards(&self, id: CardId) -> impl Iterator<Item = &Guard> {
        self.card(id).rules.guards()
    }

    /// Whether something about the attacker itself stops this block.
    pub(crate) fn guarded_from_blocks(&self, attacker: &Snap, blocker: &Snap) -> bool {
        let ctx = || self.ctx(attacker.obj.id);
        self.guards(attacker.obj.id).any(|g| match g {
            Guard::Protection { from, giver, .. } => {
                let ctx = || self.ctx(giver.unwrap_or(attacker.obj.id));
                from.as_ref().is_none_or(|f| self.matches(f, blocker, &ctx()))
            }
            Guard::Landwalk { lands, name } if !self.ignores_landwalk(attacker, blocker, name) => {
                let own = self.battlefield.iter().filter(|id| self.card(**id).controller == blocker.controller);
                let ctx = ctx();
                own.copied().any(|id| self.matches(lands, &self.snap(id), &ctx))
            }
            _ => false,
        })
    }

    /// Whether what a permanent has protects it from being a target of this card.
    pub fn is_guarded_from(&self, id: CardId, source: CardId) -> bool {
        self.guarded_from_targets(id, &self.ctx(source))
    }

    /// Whether a spell or ability with this context cannot target it.
    pub(crate) fn guarded_from_targets(&self, id: CardId, by: &Ctx) -> bool {
        // what could be cast is judged by the face it would be cast as
        let o = by.source.obj;
        let uncast = self.is_current(o) && !matches!(self.card(o.id).zone, Zone::Battlefield | Zone::Stack);
        let known = || self.known(o).filter(|_| !uncast);
        let source = || known().unwrap_or_else(|| Arc::clone(&by.source));
        self.guards(id).any(|g| match g {
            Guard::Protection { from, giver, .. } => {
                from.as_ref().is_none_or(|f| self.matches(f, &source(), &self.ctx(giver.unwrap_or(id))))
            }
            Guard::HexproofFrom(f) => {
                by.you != self.card(id).controller
                    && self.matches(f, &source(), &self.ctx(id))
                    && !self.ignores_hexproof(by.you, Target::Card(self.obj(id)))
            }
            _ => false,
        })
    }

    /// Whether `what` cannot be attached to it; `stays` if it is attached already.
    pub(crate) fn guarded_from_attachment(&self, id: CardId, what: CardId, stays: bool) -> bool {
        self.guards(id).any(|g| match g {
            Guard::Protection { from, except, giver, except_attached } => {
                let (what, ctx) = (self.snap(what), self.ctx(giver.unwrap_or(id)));
                let excepted = (stays || !except_attached)
                    && match except {
                        None => false,
                        Some(Except::These(f)) => self.matches(f, &what, &ctx),
                        Some(Except::Giver(id)) => *id == Some(what.obj.id),
                    };
                !excepted && from.as_ref().is_none_or(|f| self.matches(f, &what, &ctx))
            }
            _ => false,
        })
    }

    /// Whether something about `host` prevents damage from this source: what it deals itself if `by`,
    /// otherwise what is dealt to it.
    pub(crate) fn prevents(&self, host: &Snap, by: bool, source: &Snap, in_combat: bool) -> bool {
        // Java: `CardFactoryUtil.addReplacementEffect` only says where the card has to be for protection
        matches!(host.zone, Zone::Battlefield | Zone::Stack)
            && host.rules.guards().any(|g| match g {
                Guard::Prevent { by: deals, to, combat } => (if by { *deals } else { *to }) && (!combat || in_combat),
                Guard::Protection { from, giver, .. } if !by && host.zone == Zone::Battlefield => {
                    from.as_ref().is_none_or(|f| self.matches(f, source, &self.ctx(giver.unwrap_or(host.obj.id))))
                }
                _ => false,
            })
    }
}

impl CardRules {
    fn guards(&self) -> impl Iterator<Item = &Guard> {
        self.statics.iter().filter_map(|s| match &**s {
            Static::Guard(g) => Some(g),
            _ => None,
        })
    }

    /// Whether it can prevent damage in some way.
    pub(crate) fn shields(&self) -> bool {
        self.guards().any(|g| matches!(g, Guard::Prevent { .. } | Guard::Protection { .. }))
    }
}
