//! Playing cards while something resolves, and what leads there: madness and suspend.
//! Java: `PlayEffect`, and the `Madness` and `Suspend` triggers in `CardFactoryUtil`.

use std::sync::{Arc, LazyLock};

use forge_cards::ability::SVar;
use forge_cards::cost::Cost as ScriptCost;
use forge_cards::script::Layout;
use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::chars::mana_value;
use crate::decide::{Choice, Question};
use crate::events::{Arrival, Joins};
use crate::lasting::Until;
use crate::layers::What;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, simple};
use crate::rules::{
    AbilityChange, Alt, Amount, CardRules, Condition, Cost, CounterKind, Defined, Event, Face, Filter, Kw, KwSet, Op,
    Phase, SpendAs, Trigger, Way, Zone,
};
use crate::state::{CardId, Ctx, Game, Obj, PendingTrigger, PlayerId, Snap, Step, Target};
use crate::turn::Stop;

/// What a spell costs when an effect lets it be cast.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Price {
    /// Its usual cost, or any other it offers.
    Usual,
    Free,
    /// This instead of the mana cost.
    Instead(Box<Cost>),
    /// What it costs to suspend it.
    Suspend,
}

/// How an effect changes the casting of a spell.
#[derive(Clone, Debug)]
pub(crate) struct Terms {
    pub price: Price,
    pub alt: Option<Alt>,
    /// Exiled instead of going to the graveyard from the stack.
    pub exile: bool,
    /// The card that says so, and who gets an effect for that.
    pub by: Option<(CardId, PlayerId)>,
    /// Paid in addition.
    pub raise: Option<Cost>,
    /// What mana can be spent as though it were other mana.
    pub spend_as: Option<SpendAs>,
    /// How much less of the generic mana it costs.
    pub less: Option<Amount>,
}

#[derive(Clone, Debug)]
enum Cards {
    These(Defined),
    /// Also if they have changed zones since.
    Anywhere(Defined),
    Valid(Vec<Zone>, Filter),
    /// A new copy of the one of these whose name was chosen.
    Named(Vec<Arc<CardRules>>),
    /// A new copy of the card whose name was chosen, whichever that is.
    AnyNamed,
    /// A new copy of one of these, at random.
    AnyOf(Vec<Arc<CardRules>>),
}

/// The cards that this card lets somebody choose the name of, or `None` if that can be any.
pub(super) fn choices_of_names(l: Lower<'_>) -> Lowered<Option<Vec<Arc<CardRules>>>> {
    let face = l.script();
    let of_svars = face.svars.iter().filter_map(|(_, v)| if let SVar::Ability(a) = v { Some(a) } else { None });
    let abilities = face.abilities.iter().chain(of_svars).filter(|a| a.api == ApiType::NameCard);
    let lists: Vec<_> = abilities.filter_map(|a| a.params.get("ChooseFromList")).collect();
    if lists.is_empty() {
        return Ok(None);
    }
    let names = lists.into_iter().flat_map(|names| names.split(','));
    names.map(|name| l.card(name.trim().replace(';', ",").as_str())).collect::<Lowered<_>>().map(Some)
}

#[derive(Clone, Debug)]
pub(super) struct Play {
    cards: Cards,
    who: Defined,
    spell: Option<Filter>,
    /// `None` is every card.
    amount: Option<Amount>,
    optional: bool,
    terms: Terms,
    /// Which spells its terms exile, if not all.
    exiled: Option<Filter>,
    /// The mana values of all the spells together are at most this.
    total: Option<Amount>,
    /// The same card can be chosen again.
    repeats: bool,
    /// Casts copies and leaves the cards where they are.
    copy: bool,
    /// Casts the back of it, as a battle that was defeated is cast.
    transformed: bool,
    /// Who decides for the player who plays the card, then and while the spell resolves.
    controlled_by: Option<Defined>,
    remember: bool,
    imprint: bool,
    forget: bool,
    forget_all: bool,
    /// Cast face down as a 2/2 creature, whatever the card says. Java: `CardFactoryUtil.abilityCastFaceDown`.
    face_down: bool,
    /// An effect that turns it face up when it would deal or be dealt damage or become tapped.
    /// Java: `PlayEffect.addIllusionaryMaskReplace`.
    mask: Option<Arc<CardRules>>,
}

/// The rules of the effect that `ReplaceIlluMask$` makes, from Java's own lines.
fn mask_effect(l: Lower<'_>) -> Lowered<Arc<CardRules>> {
    let text = "If the creature that spell becomes as it resolves has not been turned face up and would assign or deal \
        damage, be dealt damage, or become tapped, instead it's turned face up and assigns or deals damage, is dealt \
        damage, or becomes tapped.";
    let lines = format!(
        "Name:Effect\n\
         R:Event$ AssignDealDamage | ValidCard$ Card.IsRemembered+faceDown | ReplaceWith$ Up | \
         ReplacementResult$ Updated | Layer$ Other | Description$ {text}\n\
         R:Event$ DealtDamage | ValidCard$ Card.IsRemembered+faceDown | ReplaceWith$ Up | ReplacementResult$ Updated | \
         Layer$ Other\n\
         R:Event$ Tap | ValidCard$ Card.IsRemembered+faceDown | ReplaceWith$ Up | ReplacementResult$ Updated | \
         Layer$ Other\n\
         T:Mode$ Countered | ValidCard$ Card.IsRemembered | TriggerZones$ Command | Static$ True | Execute$ Gone\n\
         SVar:Up:DB$ SetState | Defined$ ReplacedCard | Mode$ TurnFaceUp\n\
         SVar:Gone:DB$ ChangeZone | Defined$ Self | Origin$ Command | Destination$ Exile"
    );
    let (raw, _) = forge_cards::script::RawCard::parse(&lines);
    let (card, _) = forge_cards::compile::compile(&raw, l.types, |_| None);
    let face = card.face(0).ok_or("param Play ReplaceIlluMask")?;
    let inside = Lower { in_effect: true, trigger: None, replacing: None, replaces_self: false, inside: 0, ..l };
    let inside = inside.with_face(face);
    let mut rules = super::effect::effect_rules("CARDNAME's Effect".to_owned());
    rules.colors = l.face.colors;
    for r in &face.replacements {
        rules
            .replacements
            .push(Arc::new(crate::replace::Replacement { zones: Some(vec![Zone::Command]), ..inside.replacement(r)? }));
    }
    // Java: `addExileOnMovedTrigger` with the battlefield, then `addExileOnCounteredTrigger`
    let left = Trigger::new(
        Event::RememberedLeft { from: vec![Zone::Battlefield], to_any: true },
        simple(Op::Act(Arc::new(super::effect::End))),
        String::new(),
    );
    rules.triggers.push(Arc::new(Trigger { zones: Some(vec![Zone::Command]), immediate: true, ..left }));
    for t in &face.triggers {
        let t = inside.trigger(t)?;
        rules.triggers.push(Arc::new(Trigger { zones: Some(vec![Zone::Command]), ..t }));
    }
    rules.complete();
    Ok(Arc::new(rules))
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Play {
        return Ok(None);
    }
    let cards = match r.get("Valid") {
        // this comes before everything else that says which cards
        Some(f) => {
            aim.mark();
            r.get("Defined");
            let zones = match r.get("ValidZone") {
                None => vec![Zone::Hand],
                // cards that were only made to be copied
                Some("None") => vec![Zone::Nowhere],
                Some(names) => crate::lower::zones(names)?,
            };
            Cards::Valid(zones, l.filter_by_type(f)?)
        }
        None => {
            r.get("ValidZone");
            if r.flag("CopyFromChosenName")? {
                let cards = choices_of_names(l)?.map_or(Cards::AnyNamed, Cards::Named);
                return lower_play(l, r, cards).map(Some);
            }
            if let Some(list) = r.get("AnySupportedCard") {
                let Some(names) = list.strip_prefix("Names:").filter(|_| r.get("RandomCopied").is_some()) else {
                    return Err(r.bad("AnySupportedCard", list));
                };
                aim.mark();
                let cards = names.split(',').map(|name| l.card(&name.replace(';', ",")));
                return lower_play(l, r, Cards::AnyOf(cards.collect::<Lowered<_>>()?)).map(Some);
            }
            let who = aim.who("Self")?;
            if r.flag("ZoneRegardless")? { Cards::Anywhere(who) } else { Cards::These(who) }
        }
    };
    lower_play(l, r, cards).map(Some)
}

fn lower_play(l: Lower<'_>, r: &Reader<'_>, cards: Cards) -> Lowered<Op> {
    let price = match (r.flag("WithoutManaCost")?, r.get("PlayCost")) {
        (true, None) => Price::Free,
        (false, None) => Price::Usual,
        (false, Some("SuspendCost")) => Price::Suspend,
        (false, Some(text)) => {
            // that of the card, whatever face of it is played: `PlayEffect` asks before it looks at those
            let of_card = text.replace("ConvertedManaCost", "WholeManaCost");
            let cost = ScriptCost::parse(&of_card).map_err(|_| r.bad("PlayCost", text))?;
            Price::Instead(Box::new(l.cost(&cost)?))
        }
        (true, Some(_)) => return Err("param Play PlayCost".to_owned()),
    };
    let spend_as = match r.get("ManaConversion") {
        None => None,
        Some(how) => Some(SpendAs::read(how).ok_or_else(|| r.bad("ManaConversion", how))?),
    };
    let less = match r.get("PlayReduceCost") {
        None => None,
        Some(n) => Some(Amount::Fixed(n.parse().map_err(|_| r.bad("PlayReduceCost", n))?)),
    };
    // these are only shown to whoever chooses
    for shown in ["ShowCards", "ShowCardToActivator"] {
        r.get(shown);
    }
    let exile = match r.get("ReplaceGraveyard") {
        None => false,
        Some("Exile") => true,
        Some(z) => return Err(r.bad("ReplaceGraveyard", z)),
    };
    let spell = match r.get("ValidSA") {
        None | Some("Spell") => r.get("ValidSA").map(|_| l.filter("Spell")).transpose()?,
        // a land that is played is an ability too
        Some(f) => Some(l.filter(&f.replace("SpellAbility.", "Card."))?),
    };
    Ok(Op::Act(Arc::new(Play {
        cards,
        who: l.defined(r.get("Controller").unwrap_or("You"))?,
        spell,
        amount: match r.get("Amount") {
            Some("All") => None,
            n => Some(l.amount(n.unwrap_or("1"))?),
        },
        optional: r.flag("Optional")?,
        terms: Terms {
            price,
            // Java: `Spell.setCastFaceDown`
            alt: r.peek("CastFaceDown").map(|_| Alt::FaceDown),
            exile,
            by: None,
            raise: match r.get("PlayRaiseCost") {
                None => None,
                Some(text) => {
                    let cost = forge_cards::cost::Cost::parse(text).map_err(|_| r.bad("PlayRaiseCost", text))?;
                    Some(l.cost(&cost)?)
                }
            },
            spend_as,
            less,
        },
        exiled: r.get("ReplaceGraveyardValid").map(|f| l.filter(f)).transpose()?,
        total: r.get("WithTotalCMC").map(|n| l.amount(n)).transpose()?,
        repeats: r.flag("AllowRepeats")?,
        copy: r.flag("CopyCard")?,
        transformed: r.flag("CastTransformed")?,
        controlled_by: r.get("ControlledByPlayer").map(|d| l.defined(d)).transpose()?,
        remember: r.flag("RememberPlayed")?,
        imprint: r.flag("ImprintPlayed")?,
        forget: r.flag("ForgetPlayed")?,
        forget_all: r.flag("ForgetRemembered")?,
        face_down: r.flag("CastFaceDown")?,
        mask: if r.flag("ReplaceIlluMask")? { Some(mask_effect(l)?) } else { None },
    })))
}

impl Act for Play {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards = match &self.cards {
            Cards::These(d) => g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id).collect(),
            Cards::Anywhere(d) => {
                let cards = g.defined(d, ctx, steps).into_iter().filter_map(|t| match t {
                    Target::Card(o) => Some(o.id),
                    Target::Player(_) | Target::Ability(_) => None,
                });
                cards.filter(|id| g.card(*id).zone != Zone::Nowhere).collect()
            }
            Cards::Named(_) | Cards::AnyNamed | Cards::AnyOf(_) => Vec::new(),
            // what was only made to be copied is in no zone
            Cards::Valid(zones, f) if zones[..] == [Zone::Nowhere] => {
                let all = (0..g.cards.len()).map(|i| CardId(i as u32));
                all.filter(|id| g.card(*id).zone == Zone::Nowhere && g.matches(f, &g.snap(*id), ctx)).collect()
            }
            Cards::Valid(zones, f) => zones.iter().flat_map(|z| g.find(*z, f, ctx)).collect(),
        };
        let Some(&p) = g.defined_players(&self.who, ctx, steps).first() else { return Ok(()) };
        let cards = match &self.cards {
            Cards::Named(list) => {
                let name = g.chosen(ctx).names.last().cloned();
                let chosen = list.iter().find(|c| Some(&c.name) == name.as_ref());
                chosen.map(|rules| g.create(Arc::clone(rules), p, Zone::Nowhere, true)).into_iter().collect()
            }
            // Java: `CardDb.getUniqueByName`
            Cards::AnyNamed => match g.chosen(ctx).names.last().cloned() {
                None => Vec::new(),
                Some(name) => match g.library.find(&name) {
                    Ok(rules) => vec![g.create(rules, p, Zone::Nowhere, true)],
                    Err(why) => {
                        g.note(Kind::Other, |s| s.text(format!("{name} cannot be cast: {why}")));
                        Vec::new()
                    }
                },
            },
            Cards::AnyOf(list) => {
                let all: Vec<_> = (0..list.len()).collect();
                let names: Vec<_> = list.iter().map(|c| c.name.as_str()).collect();
                let given = io[g.who_decides(p)].random_name(g, p, &names, 0);
                let chosen = given.or_else(|| g.random_one("PlayEffect", &all));
                chosen
                    .and_then(|i| list.get(i).cloned())
                    .map(|rules| g.create(rules, p, Zone::Nowhere, true))
                    .into_iter()
                    .collect()
            }
            _ => cards,
        };
        let amount = self.amount.as_ref().map(|n| g.amount(n, ctx, steps));
        // Java: `PlayEffect` with `ControlledByPlayer$`, as `Player.addController`
        let by = self.controlled_by.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied());
        let reign = by.map(|by| g.give_reign(p, by));
        let played = self.play(g, io, ctx, p, cards, amount);
        if let Some(reign) = reign {
            g.end_reign(p, reign);
        }
        let played = played?;
        if let Some(by) = by {
            for id in &played {
                if g.card(*id).zone == Zone::Stack {
                    g.card_mut(*id).decided_while_resolving = Some(by);
                }
            }
        }
        for played in played {
            let now = Target::Card(g.obj(played));
            if self.remember {
                g.remember(ctx, [now]);
            }
            if self.imprint {
                g.imprint(ctx, [g.obj(played)]);
            }
            if self.forget_all {
                g.forget_all(ctx);
            }
            if self.forget {
                g.forget(ctx, now);
            }
        }
        Ok(())
    }
}

impl Play {
    /// Lets `p` play some of these cards. Returns those that were played.
    pub(super) fn play(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &Ctx,
        p: PlayerId,
        cards: Vec<CardId>,
        amount: Option<i32>,
    ) -> Result<Vec<CardId>, Stop> {
        Ok(self.attempt(g, io, ctx, p, cards, amount)?.0)
    }

    /// The same, and whether something could not be cast although somebody wanted to.
    pub(super) fn attempt(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &Ctx,
        p: PlayerId,
        mut cards: Vec<CardId>,
        amount: Option<i32>,
    ) -> Result<(Vec<CardId>, bool), Stop> {
        let mut failed = false;
        let source = Some(ctx.source.obj.id);
        let mut played = Vec::new();
        if self.spell.is_some() {
            cards.retain(|id| !self.ways(g, ctx, p, *id).is_empty());
        }
        let mut left = amount.unwrap_or(cards.len() as i32);
        // then it is enough to ask whether to play it
        let single = cards.len() == 1 && left == 1 && self.optional;
        let mut most = self.total.as_ref().map(|n| g.amount(n, ctx, &[]));
        let value = |g: &Game, id: CardId, way: &Way| mana_value(&g.as_face(id, g.face_cast(id, *way)));
        while !cards.is_empty() && left > 0 {
            if let Some(most) = most {
                cards.retain(|id| self.ways(g, ctx, p, *id).iter().any(|way| value(g, *id, way) <= most));
                if cards.is_empty() {
                    break;
                }
            }
            let id = if single {
                cards[0]
            } else {
                let choices = cards.iter().copied().map(Choice::Card).collect();
                let question = Question::Find("a card to play".to_owned());
                let min = usize::from(!self.optional);
                let Some(&id) = g.ask_cards(io, p, question, source, choices, min, 1)?.first() else { break };
                id
            };
            if !self.repeats {
                cards.retain(|c| *c != id);
            }
            let mut ways = self.ways(g, ctx, p, id);
            ways.retain(|way| most.is_none_or(|most| value(g, id, way) <= most));
            if ways.is_empty() {
                // Java: `PlayEffect` asks whether to play the only card before it looks at what can be cast of it
                // (Quicksilver Sea with a land and no land play left; Feast of Blood without two Vampires)
                let text = format!("play {}", g.name(id));
                if single && !g.ask_yes(io, p, Question::May(text), source)? {
                    continue;
                }
                // Java: `PlayEffect` turns a card up to look at what can be cast, and only turns it down again if
                // it is declined or nothing is picked. If there is nothing to cast it stays face up
                if g.card(id).face.is_down() && g.show_face(id, Face::Original) {
                    g.refresh();
                }
                continue;
            }
            let before = g.clone();
            let was_down = g.card(id).face.is_down();
            let id = if self.copy {
                let copy = g.create(Arc::clone(&g.card(id).whole), p, g.card(id).zone, true);
                g.card_mut(copy).entered_turn = g.card(id).entered_turn;
                io[g.who_decides(p)].copied(g, copy);
                copy
            } else {
                id
            };
            let choices = ways.iter().map(|way| Choice::CastAs(id, *way)).collect();
            // Java: `getAbilityToPlay` only asks if there are several ways, and then takes no for an answer. What
            // is optional can still be given up later, when it comes to targets and costs
            let forced = |way: &Way| {
                !self.optional
                    && !crate::cast::may_be_declined(&g.as_face(id, way.face).rules, *way, &self.terms)
                    && g.takes_no_mana(p, id, *way, &self.terms)
                    && g.could_pay_for(p, id, *way, &self.terms)
            };
            let min = usize::from(ways.len() == 1 && forced(&ways[0]));
            let picked = g.ask(io, p, Question::PlayAs, Some(id), choices, min, 1)?.first().copied();
            if self.repeats {
                // Java counts an attempt that comes to nothing
                left -= i32::from(picked.is_none());
            }
            let Some(i) = picked else {
                *g = before;
                continue;
            };
            left -= 1;
            let way = ways[i];
            most = most.map(|most| most - value(g, id, &way));
            if way.alt.is_none() && g.as_face(id, way.face).rules.is(CoreType::Land) {
                g.play_land(io, p, id, way)?;
                played.push(id);
                continue;
            }
            let mut terms = Terms { by: source.map(|id| (id, ctx.you)), ..self.terms.clone() };
            if terms.price == Price::Suspend {
                let Some((_, cost)) = g.card(id).rules.suspend.clone() else { continue };
                terms.price = Price::Instead(Box::new(cost));
            }
            if let Some(f) = &self.exiled {
                let spell = g.as_face(id, g.face_cast(id, way));
                terms.exile &= g.matches(f, &Snap { zone: Zone::Stack, controller: p, ..Snap::clone(&spell) }, ctx);
            }
            let mask = |g: &mut Game| {
                if let Some(rules) = &self.mask {
                    let source = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
                    let effect = g.add_effect(Arc::clone(rules), ctx.you, &source, Vec::new());
                    g.card_mut(effect).remembered = vec![Target::Card(g.obj(id))];
                }
            };
            mask(g);
            // what forbids casting it says no only now
            let spell = g.as_face(id, g.face_cast(id, way));
            let forbidden = g.cant_cast(p, &spell, g.sorcery_time(p));
            if !forbidden && g.cast(io, p, id, way, Some(&terms))? {
                played.push(id);
            } else {
                *g = before;
                // nothing takes back the effect of Illusionary Mask (seed 99200, game 53)
                mask(g);
                // Java: `PlayEffect` turned it up to cast it, and nothing turns it down if that fails
                if was_down && !self.copy && g.show_face(id, Face::Original) {
                    g.refresh();
                }
                failed = true;
            }
        }
        Ok((played, failed))
    }

    /// Java: `AbilityUtils.getSpellsFromPlayEffect`.
    pub(super) fn ways(&self, g: &Game, ctx: &Ctx, p: PlayerId, id: CardId) -> Vec<Way> {
        let whole = &g.card(id).whole;
        let faces: &[Face] = match whole.layout {
            _ if self.transformed => &[Face::Backside],
            Layout::Split => &[Face::LeftSplit, Face::RightSplit, Face::Original],
            Layout::Modal => &[Face::Original, Face::Backside],
            Layout::Adventure | Layout::Omen | Layout::Vengeance => &[Face::Original, Face::Secondary],
            _ => &[Face::Original],
        };
        let usual = self.terms.price == Price::Usual;
        let mut out = Vec::new();
        for &face in faces {
            if whole.face(face).is_none() {
                continue;
            }
            let now = g.as_face(id, face);
            let rules = &now.rules;
            let way = Way { face, alt: None, permit: Some(crate::rules::Permit::Effect) };
            if rules.is(CoreType::Land) {
                if g.active == p && g.has_land_play(p) && self.spell.is_none() {
                    out.push(way);
                }
                continue;
            }
            if !(whole.layout == Layout::Split && face == Face::Original)
                && (!rules.aftermath || g.card(id).zone == Zone::Graveyard)
                && (rules.mana_cost.is_some() || self.terms.price != Price::Usual)
            {
                out.push(way);
            }
            for (i, alt) in rules.ways.iter().enumerate() {
                let allowed = usual && alt.is_spell() || alt.can_be_free() && alt.from == Zone::Hand;
                if allowed && (alt.alt != Alt::Fuse || g.card(id).zone == Zone::Hand) {
                    out.push(Way { alt: Some(i), ..way });
                }
            }
        }
        // `PlayEffect` only filters by `ValidSA$`, so it asks whether to cast a copy of a named card that nothing lets be
        // cast, and that only fails then (Discord, Lord of Disharmony after Calamity's Wake, seed 99300, game 3). The
        // same for a card in the library with Weathered Runestone there (Underdark Beholder, seed 97200, game 201)
        let asks = self.optional && self.spell.is_some();
        out.retain(|way| {
            let spell = g.as_face(id, g.face_cast(id, *way));
            if asks { g.could_be_cast(p, &spell) } else { g.can_be_cast_now(p, &spell, false) }
        });
        out.retain(|way| {
            let Some(f) = &self.spell else { return true };
            let snap = Snap {
                zone: Zone::Stack,
                controller: p,
                x_paid: 0,
                ..Snap::clone(&g.as_face(id, g.face_cast(id, *way)))
            };
            g.matches(f, &snap, ctx)
        });
        if self.face_down && !out.is_empty() {
            return vec![Way { face: Face::FaceDown, alt: None, permit: Some(crate::rules::Permit::Effect) }];
        }
        out
    }
}

// --- madness ---

/// Cast it for its miracle cost, or keep it.
#[derive(Debug)]
struct Miracle(Cost);

impl Act for Miracle {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if g.is_current(o)
            && let Some(cost) = g.full_cost(o.id, &self.0).map(std::borrow::Cow::into_owned)
        {
            let price = Price::Instead(Box::new(cost));
            let play =
                Play::one(Terms { price, alt: None, exile: false, by: None, raise: None, spend_as: None, less: None });
            play.play(g, io, ctx, ctx.you, vec![o.id], Some(1))?;
        }
        Ok(())
    }
}

/// Cast it for its madness cost, or put it into the graveyard.
#[derive(Debug)]
struct Madness(Cost);

impl Act for Madness {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if !g.is_current(o) {
            return Ok(());
        }
        let Some(cost) = g.full_cost(o.id, &self.0).map(std::borrow::Cow::into_owned) else {
            g.move_cards(io, &[o.id], Zone::Graveyard)?;
            return Ok(());
        };
        let play = Play::one(Terms {
            price: Price::Instead(Box::new(cost)),
            alt: Some(Alt::Madness),
            exile: false,
            by: None,
            raise: None,
            spend_as: None,
            less: None,
        });
        if play.play(g, io, ctx, ctx.you, vec![o.id], Some(1))?.is_empty() {
            g.move_cards(io, &[o.id], Zone::Graveyard)?;
        }
        Ok(())
    }
}

// --- suspend ---

#[derive(Debug)]
struct Tick;

impl Act for Tick {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if g.is_current(o) {
            g.remove_counters(o.id, &time(), 1, Some(ctx.you));
        }
        Ok(())
    }
}

#[derive(Debug)]
struct PlaySuspended;

impl Act for PlaySuspended {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if g.is_current(o) {
            let play = Play::one(Terms {
                price: Price::Free,
                alt: Some(Alt::Suspended),
                exile: false,
                by: None,
                raise: None,
                spend_as: None,
                less: None,
            });
            play.play(g, io, ctx, ctx.you, vec![o.id], Some(1))?;
        }
        Ok(())
    }
}

/// Casts a card out of a library that is being searched, if the player wants to.
pub(super) fn while_searching(g: &mut Game, io: Io<'_, '_>, ctx: &Ctx, p: PlayerId, id: CardId) -> Result<bool, Stop> {
    let terms =
        Terms { price: Price::Usual, alt: None, exile: false, by: None, raise: None, spend_as: None, less: None };
    let play = Play { optional: true, ..Play::one(terms) };
    Ok(!play.play(g, io, ctx, p, vec![id], Some(1))?.is_empty())
}

impl Play {
    /// The player may cast one particular card for free, if it is one of these spells.
    pub(super) fn free(spell: Filter) -> Self {
        let terms =
            Terms { price: Price::Free, alt: None, exile: false, by: None, raise: None, spend_as: None, less: None };
        Self { spell: Some(spell), ..Self::one(terms) }
    }

    /// The player may cast one particular card.
    fn one(terms: Terms) -> Self {
        Self {
            cards: Cards::These(Defined::Source),
            who: Defined::You,
            spell: None,
            amount: Some(Amount::Fixed(1)),
            optional: true,
            terms,
            exiled: None,
            total: None,
            repeats: false,
            copy: false,
            transformed: false,
            controlled_by: None,
            remember: false,
            imprint: false,
            forget: false,
            forget_all: false,
            face_down: false,
            mask: None,
        }
    }
}

fn time() -> CounterKind {
    CounterKind::Named("TIME".into())
}

impl Game {
    /// Puts an ability of a card in line that only exists in Java's code for a keyword.
    pub(crate) fn line_up(&mut self, id: CardId, act: Arc<dyn Act>, text: &str, conditions: Vec<Condition>) {
        let trigger = Trigger {
            conditions,
            ..Trigger::new(
                Event::Phase {
                    phases: vec![Phase::Upkeep],
                    player: Filter(Vec::new()),
                    second_main: false,
                    first_ever: false,
                },
                simple(Op::Act(act)),
                text.to_owned(),
            )
        };
        let ctx = self.ctx(id);
        self.pending.push(PendingTrigger { trigger: Arc::new(trigger), ctx, ability: None, ask_first: false });
    }

    /// The first card a player draws in a turn can be revealed and cast.
    pub(crate) fn offer_miracle(&mut self, id: CardId) {
        for cost in self.card(id).rules.miracle.clone() {
            let text = format!("{} - Miracle", self.name(id));
            self.line_up(id, Arc::new(Miracle(cost)), &text, Vec::new());
            self.pending.iter_mut().next_back().into_iter().for_each(|t| t.ask_first = true);
        }
    }

    /// A card with madness was discarded into exile.
    pub(crate) fn offer_madness(&mut self, id: CardId) {
        if let Some(cost) = self.card(id).rules.madness.clone() {
            self.line_up(id, Arc::new(Madness(cost)), "Play Madness", Vec::new());
        }
    }

    pub(crate) fn is_suspended(&self, id: CardId) -> bool {
        let card = self.card(id);
        card.zone == Zone::Exile && card.rules.has_suspend && self.snap(id).counters(&time()) > 0
    }

    pub(crate) fn suspend(&mut self, io: Io<'_, '_>, id: CardId, counters: i32) -> Result<(), Stop> {
        self.move_cards(io, &[id], Zone::Exile)?;
        self.add_counters(io, self.card(id).controller, id, &time(), counters)?;
        Ok(())
    }

    /// The triggers of suspended cards at the beginning of their owner's upkeep.
    pub(crate) fn tick_suspended(&mut self) {
        for id in self.player(self.active).exile.clone() {
            if self.is_suspended(id) {
                let text = "At the beginning of your upkeep, if this card is suspended, remove a time counter from it";
                self.line_up(id, Arc::new(Tick), text, Vec::new());
            }
        }
    }

    /// The last time counter was removed from a suspended card.
    pub(crate) fn play_suspended(&mut self, id: CardId) {
        let text = "When the last time counter is removed from this card, if it's exiled, you may play it \
                        without paying its mana cost if able. If you can't, it remains exiled. If you cast a \
                        creature spell this way, it gains haste until you lose control of the spell or the \
                        permanent it becomes.";
        self.line_up(id, Arc::new(PlaySuspended), text, Vec::new());
    }
}

// --- permanents that only stay for a while ---

/// Where a permanent goes at the beginning of the next end step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Departure {
    Hand,
    Sacrifice,
    Exile,
    /// Exiled, and its owner may cast it from there on a later turn.
    Warp,
}

#[derive(Debug)]
struct Depart(Vec<Obj>, Departure);

impl Act for Depart {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let mut cards: Vec<_> = self.0.iter().filter(|o| g.on_battlefield(**o)).map(|o| o.id).collect();
        match self.1 {
            Departure::Hand => {
                g.move_cards(io, &cards, Zone::Hand)?;
            }
            Departure::Sacrifice => {
                cards.retain(|id| g.card(*id).controller == ctx.you);
                g.sacrifice(io, &cards)?;
            }
            Departure::Exile | Departure::Warp => {
                g.move_cards(io, &cards, Zone::Exile)?;
                for id in cards {
                    let card = g.card_mut(id);
                    card.warped = self.1 == Departure::Warp && card.zone == Zone::Exile;
                }
            }
        }
        Ok(())
    }
}

/// An ability that waits for the next end step, or for the next upkeep of its controller.
#[derive(Clone, Debug)]
pub struct Later {
    act: Arc<dyn Act>,
    ctx: Ctx,
    text: String,
    /// The next end step or cleanup step, or the next upkeep of its controller.
    when: Phase,
}

/// Whoever controls the permanent that the spell became sacrifices it.
#[derive(Debug)]
struct SacrificeAfterFlash(Obj);

impl Act for SacrificeAfterFlash {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, _: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let permanent = Obj { stay: self.0.stay + 1, ..self.0 };
        if g.on_battlefield(permanent) {
            g.sacrifice(io, &[permanent.id])?;
        }
        Ok(())
    }
}

impl Game {
    /// A spell with `MayFlashSac` that was cast when no sorcery could be.
    pub(crate) fn sacrifice_after_flash(&mut self, id: CardId, you: PlayerId) {
        let text = format!("At the beginning of the next cleanup step, sacrifice {}.", self.name(id));
        let ctx = Ctx { you, ..self.ctx(id) };
        let act = Arc::new(SacrificeAfterFlash(self.obj(id)));
        self.later.push(Later { act, ctx, text, when: Phase::Cleanup });
    }
}

/// Cast it for free once more. Java: the `Rebound` replacement in `CardFactoryUtil`.
#[derive(Debug)]
struct Rebound(Obj);

impl Act for Rebound {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        if g.is_current(self.0) {
            let play = Play::one(Terms {
                price: Price::Free,
                alt: None,
                exile: false,
                by: None,
                raise: None,
                spend_as: None,
                less: None,
            });
            play.play(g, io, ctx, ctx.you, vec![self.0.id], Some(1))?;
        }
        Ok(())
    }
}

/// Puts the source onto the battlefield from the graveyard for the rest of the turn.
#[derive(Debug)]
pub(crate) struct Unearth;

impl Act for Unearth {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if !g.is_current(o) || g.card(o.id).zone != Zone::Graveyard {
            return Ok(());
        }
        g.move_cards(io, &[o.id], Zone::Battlefield)?;
        if g.card(o.id).zone == Zone::Battlefield {
            g.card_mut(o.id).unearthed = true;
            g.leave_later(o.id, &[o.id], Departure::Exile, ctx.you);
        }
        Ok(())
    }
}

/// What Forge keeps in the command zone although the rules here are kept elsewhere: it goes once the card it
/// is about leaves this zone.
fn notice(from: Zone) -> Arc<CardRules> {
    let mut rules = super::effect_rules("CARDNAME's Effect".to_owned());
    let event = Event::RememberedLeft { from: vec![from], to_any: true };
    let end = Trigger::new(event, simple(Op::Act(Arc::new(super::effect::End))), String::new());
    rules.triggers.push(Arc::new(Trigger { zones: Some(vec![Zone::Command]), immediate: true, ..end }));
    rules.complete();
    Arc::new(rules)
}

impl Game {
    /// Says that a spell is exiled instead of going to a graveyard, which [`Game::leave_stack`] sees to. Java:
    /// `PlayEffect.addReplaceGraveyardEffect`.
    pub(crate) fn exiled_when_done(&mut self, id: CardId, by: CardId, you: PlayerId) {
        static NOTICE: LazyLock<Arc<CardRules>> = LazyLock::new(|| notice(Zone::Stack));
        self.card_mut(id).exile_after = true;
        let (spell, host) = (self.obj(id), self.snap(by));
        let effect = self.add_effect(Arc::clone(&NOTICE), you, &host, vec![Until::EndOfTurn]);
        self.card_mut(effect).remembered.push(Target::Card(spell));
    }
}

/// Makes a copy of the exiled source for each opponent, which has to attack them this turn.
#[derive(Debug)]
pub(crate) struct Encore(pub Arc<CardRules>);

impl Act for Encore {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        static NOTICE: LazyLock<Arc<CardRules>> = LazyLock::new(|| notice(Zone::Battlefield));
        let opponents = g.opponents(ctx.you);
        let new = opponents.iter().map(|_| g.create(Arc::clone(&self.0), ctx.you, Zone::Nowhere, true));
        let tokens: Vec<_> = new.collect();
        let made = g.move_cards(io, &tokens, Zone::Battlefield)?;
        for (o, opponent) in made.iter().zip(opponents) {
            g.card_mut(o.id).must_attack = Some(opponent);
            let effect = g.add_effect(Arc::clone(&NOTICE), ctx.you, &ctx.source, vec![Until::EndOfTurn]);
            g.card_mut(effect).remembered.extend([Target::Card(*o), Target::Player(opponent)]);
        }
        let haste = AbilityChange::keywords(KwSet::EMPTY.with(Kw::Haste));
        // for good, as Java's script for it has no `PumpDuration$`. That shows if something keeps them
        g.alter(made, vec![What::Abilities(Arc::new(haste))], Vec::new());
        g.leave_later(ctx.source.obj.id, &tokens, Departure::Sacrifice, ctx.you);
        Ok(())
    }
}

/// Puts the source from hand onto the battlefield tapped, attacking like the creature returned for it.
#[derive(Debug)]
pub(crate) struct Ninjutsu;

impl Act for Ninjutsu {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        // a commander can do that from the command zone as well
        if g.is_current(o) && matches!(g.card(o.id).zone, Zone::Hand | Zone::Command) {
            let attacks = g.instead_of_paid(o).map(|defender| (o.id, Joins::Ninja(defender))).into_iter().collect();
            let how = Arrival { tapped: true, attacks, ..Arrival::default() };
            g.move_cards_with(io, &[o.id], Zone::Battlefield, &how)?;
        }
        Ok(())
    }
}

impl Game {
    /// Whom something attacks as it enters, if an attacking creature was returned for it: the same one. It
    /// does so already when anything notices that it has entered.
    pub(crate) fn instead_of_paid(&self, o: Obj) -> Option<Target> {
        let stand_ins = &self.combat.as_ref()?.stand_ins;
        stand_ins.iter().find(|(paid_for, _)| *paid_for == o).map(|(_, defender)| *defender)
    }

    /// Java: `SpellAbilityEffect.registerDelayedTrigger`.
    fn leave_later(&mut self, host: CardId, cards: &[CardId], how: Departure, you: PlayerId) {
        let name = cards.iter().map(|id| self.name(*id)).collect::<Vec<_>>().join(" and ");
        let text = match how {
            Departure::Hand => format!("Return {name} to your hand at the beginning of the next end step."),
            Departure::Sacrifice => format!("Sacrifice {name} at the beginning of the next end step."),
            Departure::Exile | Departure::Warp => format!("Exile {name} at the beginning of the next end step."),
        };
        let ctx = Ctx { you, ..self.ctx(host) };
        self.later.push(Later {
            act: Arc::new(Depart(cards.iter().map(|id| self.obj(*id)).collect(), how)),
            ctx,
            text,
            when: Phase::End,
        });
    }

    /// What happens after a permanent spell that was cast in a special way has resolved. Java:
    /// `PermanentEffect.resolve`.
    pub(crate) fn settle_in(&mut self, id: CardId, you: PlayerId) {
        let how = match self.card(id).cast.and_then(|c| c.alt) {
            Some(Alt::Dash) => Departure::Hand,
            Some(Alt::Blitz) => Departure::Sacrifice,
            Some(Alt::Warp) => Departure::Warp,
            _ => return,
        };
        // Forge puts an Aura there in another way, and forgets about this
        if self.card(id).zone == Zone::Battlefield && self.card(id).rules.enchant.is_none() {
            self.leave_later(id, &[id], how, you);
        }
    }

    /// Exiles a spell that resolved, to be cast again in the next upkeep.
    pub(crate) fn rebound(&mut self, io: Io<'_, '_>, id: CardId, you: PlayerId) -> Result<(), Stop> {
        let name = self.name(id).to_owned();
        self.move_cards(io, &[id], Zone::Exile)?;
        let text = format!("At the beginning of your next upkeep, you may cast {name} without paying its mana cost.");
        let ctx = Ctx { you, ..self.ctx(id) };
        self.later.push(Later { act: Arc::new(Rebound(self.obj(id))), ctx, text, when: Phase::Upkeep });
        Ok(())
    }

    /// Puts what waited for this step in line.
    pub(crate) fn no_longer_later(&mut self, phase: Phase) {
        let active = self.active;
        let due = |l: &Later| l.when == phase && (phase != Phase::Upkeep || l.ctx.you == active);
        let (now, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.later).into_iter().partition(due);
        self.later = rest;
        for Later { act, ctx, text, when } in now {
            let id = ctx.source.obj.id;
            self.line_up(id, act, &text, Vec::new());
            if let Some(t) = self.pending.last_mut() {
                t.ctx = ctx;
                Arc::make_mut(&mut t.trigger).optional = (when == Phase::Upkeep).then_some(Defined::You);
            }
        }
    }
}
