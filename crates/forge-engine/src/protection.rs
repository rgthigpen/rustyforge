//! Protection, hexproof from something, landwalk and "prevent all damage" lines.
//!
//! Java writes these out as several static abilities and replacement effects each, in
//! `CardFactoryUtil.addStaticAbility` and `addReplacementEffect`. All of them are about the card
//! that has them, so here they are asked of that card only.

use std::sync::Arc;

use forge_cards::mana::Colors;

use crate::filters::Fact;
use crate::lower::{Lower, Lowered};
use crate::quirks::Quirk;
use crate::rules::{CardRules, Defined, Filter, Gained, OfGiver, Prop, Static, Whose, Zone};
use crate::state::{CardId, Ctx, Game, PlayerId, Snap, Target};
use crate::statics::AbilityFilter;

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
    /// From such abilities, whatever they come from.
    HexproofFromKind(AbilityFilter),
    /// Cannot be blocked by a player who controls one of these.
    Landwalk {
        lands: Filter,
        name: String,
        /// The card that gives it, if that is where the type was chosen.
        giver: Option<CardId>,
    },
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
            // Java: `Protection.getProtectionValid`
            let given = match fields[0] {
                "Card.ColorsYouCtrl" => Some(OfGiver::ColorsYouCtrl),
                "Card.cmcNEChosenNumber,Emblem" => Some(OfGiver::NotChosenNumber),
                _ => None,
            };
            let from = match fields[0] {
                "ChosenName" => "Card.NamedCard".to_owned(),
                "ChosenType" => "Card.ChosenType".to_owned(),
                "Player.PlayerUID_ChosenPlayerUID" => "Card.ChosenCtrl,Emblem.ChosenCtrl".to_owned(),
                "Player.Opponent" => "Card.OppCtrl".to_owned(),
                who if who.starts_with("Player") => format!("Card.ControlledBy {who},Emblem.ControlledBy {who}"),
                other => other.to_owned(),
            };
            Guard::Protection {
                from: Some(match given {
                    Some(given) => self.filter_with("Card", Prop::Given(given))?,
                    None => self.filter(&from)?,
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
                // the colors that it has itself. Java gives one for each when it applies the ability
                Some("cardColors") => Some(self.filter("Card.SharesColorWith")?),
                Some("colorsYouCtrl") => Some(self.filter("Card.SharesColorWith Valid Permanent.YouCtrl")?),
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
            let kind = AbilityFilter::parse(kind).ok_or_else(|| format!("keyword Hexproof from {kind}"))?;
            rules.statics.push(Arc::new(Static::Guard(Guard::HexproofFromKind(kind))));
            return Ok(());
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
                rules.statics.push(Arc::new(Static::Guard(Guard::Landwalk { lands, name, giver: None })));
            }
            return Ok(());
        }
        let kind = details.split(':').next().unwrap_or_default();
        let lands = self.filter(if kind == "ChosenType" { "Land.ChosenType" } else { kind })?;
        let name = format!("Landwalk:{details}");
        rules.statics.push(Arc::new(Static::Guard(Guard::Landwalk { lands, name, giver: None })));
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

    /// These abilities as `giver` gives them, if it matters who does.
    /// `host` is the card whose abilities they are for "ORIGINALHOST", and `giver` the one that gives them.
    pub(crate) fn given_by(&self, host: crate::state::Obj, giver: CardId) -> Option<Self> {
        let gives =
            |g: &Self| g.activated.iter().any(|a| a.giver.is_some()) || g.triggers.iter().any(|t| t.giver.is_some());
        if gives(self) {
            let mut own = self.clone();
            for a in own.activated.iter_mut().filter(|a| a.giver.is_some()) {
                Arc::make_mut(a).given_by(host);
            }
            for t in own.triggers.iter_mut().filter(|t| t.giver.is_some()) {
                Arc::make_mut(t).given_by(host);
            }
            return Some(own.with_giver(giver).unwrap_or(own));
        }
        self.with_giver(giver)
    }

    fn with_giver(&self, giver: CardId) -> Option<Self> {
        let of_player = |w: &Whose| matches!(w, Whose::Defined(Defined::ChosenPlayer));
        let chosen = |p: &(bool, Prop)| match &p.1 {
            Prop::ChosenColor(_) | Prop::ChosenType | Prop::ChosenCard(_) | Prop::Given(_) => true,
            Prop::ControlledBy(who) => of_player(who),
            Prop::Fact(f) => matches!(f, Fact::Named),
            _ => false,
        };
        let wants = |s: &Arc<Static>| match &**s {
            Static::Guard(Guard::Protection { except: Some(Except::Giver(None)), .. }) => true,
            Static::Guard(Guard::Protection { from: Some(f), giver: None, .. }) => {
                f.0.iter().flat_map(|a| &a.props).any(chosen)
            }
            Static::Guard(Guard::Landwalk { lands, giver: None, .. }) => {
                lands.0.iter().flat_map(|a| &a.props).any(chosen)
            }
            _ => false,
        };
        if !self.named.iter().any(|n| n.gain.statics.iter().any(wants)) {
            return None;
        }
        let mut own = self.clone();
        for s in own.named.iter_mut().flat_map(|n| &mut n.gain.statics).filter(|s| wants(s)) {
            match Arc::make_mut(s) {
                Static::Guard(Guard::Protection { except, giver: by, .. }) => {
                    *by = Some(giver);
                    if *except == Some(Except::Giver(None)) {
                        *except = Some(Except::Giver(Some(giver)));
                    }
                }
                Static::Guard(Guard::Landwalk { giver: by, .. }) => *by = Some(giver),
                _ => {}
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
        self.guards(attacker.obj.id).any(|g| match g {
            Guard::Protection { from, giver, .. } => {
                let ctx = || self.ctx(giver.unwrap_or(attacker.obj.id));
                from.as_ref().is_none_or(|f| self.matches(f, blocker, &ctx()))
            }
            Guard::Landwalk { lands, name, giver } => {
                let ctx = self.ctx(giver.unwrap_or(attacker.obj.id));
                let chosen = self.chosen(&ctx).types.clone().unwrap_or_default();
                if self.ignores_landwalk(attacker, blocker, &name.replace("ChosenType", &chosen)) {
                    return false;
                }
                let own = self.battlefield.iter().filter(|id| self.card(**id).controller == blocker.controller);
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
            Guard::HexproofFromKind(kind) => {
                by.you != self.card(id).controller
                    && kind.matches(by.kind, false)
                    && !self.ignores_hexproof(by.you, Target::Card(self.obj(id)))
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
        let plain = (!by && self.is_odd(Quirk::ColorlessSource, Some(source), None)).then(|| {
            let mut plain = Snap::clone(source);
            Arc::make_mut(&mut plain.rules).colors = Colors::NONE;
            plain
        });
        let source = plain.as_ref().unwrap_or(source);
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
    pub(crate) fn guards(&self) -> impl Iterator<Item = &Guard> {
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
