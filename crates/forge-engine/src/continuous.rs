//! Reads `S:Mode$ Continuous` lines, and the keywords and abilities that effects give to cards.

use std::sync::Arc;

use forge_cards::ability::{AbilityKind, SVar};
use forge_cards::keyword::KeywordLine;
use forge_cards::mana::Colors;
use forge_cards::types::{Cleared, TypeChange};

use crate::lower::{Lower, Lowered, Missing, Reader, evergreen, measures_size, special_flags, zone};
use crate::rules::{
    AbilityChange, Affected, Alternative, Amount, Base, Blocks, CardRules, Casting, ColorChange, Condition,
    CopiedAbilities, CopiedFrom, Count, Defined, Duration, GIVER, Gained, Kw, KwSet, LandPlays, Losing, MaxHand,
    Modifiers, Named, Pays, Prop, SharedKeywords, SpendAs, Static, UntapLimit, Votes, Zone,
};

/// How scripts say "its mana cost" in a keyword for other cards.
const OWN_MANA: &str = "CardManaCost";

/// Keywords that an effect gives, as it has them.
#[derive(Debug, Default)]
pub(crate) struct Granted {
    pub gain: Gained,
    pub hidden: KwSet,
    /// How often power and toughness trade places.
    pub switches: usize,
}

/// Whether an ability says something about the card that gives it.
fn asks_for_giver<T: std::fmt::Debug>(ability: &T) -> bool {
    let text = format!("{ability:?}");
    text.contains("OriginalHost") || text.contains(&format!("{:?}", GIVER.id))
}

impl<'a> Lower<'a> {
    pub(crate) fn continuous(self, r: &Reader<'_>, mut conditions: Vec<Condition>) -> Lowered<Static> {
        // Java: `hasParam`, so Fallaji Wayfarer has one although its script says "False"
        let cda = r.get("CharacteristicDefining").is_some();
        if cda && let Some(z) = r.get("ExcludeZone") {
            let value = Amount::Count(Box::new(Count::Cards(crate::lower::zone(z)?, self.filter("Card.Self")?)));
            conditions.push(Condition { value, cmp: crate::rules::Cmp::Eq, to: Amount::Fixed(0) });
        }
        let zones = r.get("EffectZone").map_or(Ok(vec![Zone::Battlefield]), zone_list);
        // an effect is never anywhere else
        let zones = if self.in_effect { vec![Zone::Command] } else { zones? };
        let filter = r.get("Affected").map(|f| self.filter(f)).transpose()?;
        let affected_zones = match r.get("AffectedZone") {
            None => vec![Zone::Battlefield],
            Some(z) => {
                if r.get("AffectedDefined").is_some() && z != "Battlefield" {
                    // Java looks at both only for cards about to enter
                    return Err(r.bad("AffectedZone", z));
                }
                zone_list(z)?
            }
        };
        let affected = match (r.get("AffectedDefined"), filter) {
            (Some("Enchanted" | "Equipped" | "AttachedBy Self"), f) => Affected::AttachedTo(f),
            (Some("Self"), f) => Affected::Source(f),
            (Some("EffectSource"), None) => Affected::Filter(self.filter("Card.EffectSource")?),
            (Some(d), _) => return Err(r.bad("AffectedDefined", d)),
            (None, _) if cda => Affected::Source(None),
            (None, Some(f)) => Affected::Filter(f),
            (None, None) => return Err("param Continuous without Affected".to_owned()),
        };
        // such amounts are worked out for each affected card, not for the source
        let amount = |key: &str| {
            let Some(text) = r.get(key) else { return Ok(None) };
            // put in for each card that gets this ability. Java: `StaticAbilityContinuous`
            if text == "ConvertedManaCost" && self.giving > 0 {
                return Ok(Some(Amount::Count(Box::new(Count::SourceManaValue))));
            }
            let amount = if key.starts_with("Add") { self.change(text)? } else { self.amount(text)? };
            let each = text.contains("Affected");
            Ok::<_, Missing>(Some(if each { Amount::Count(Box::new(Count::ForAffected(amount))) } else { amount }))
        };
        let abilities = self.static_abilities(r)?;
        let copied_from = || r.get("GainsAbilitiesOfZones").map_or(Ok(vec![Zone::Battlefield]), zone_list);
        let stickers = match (r.get("GainsStickerAbilitiesOfDefined"), r.get("GainsStickerAbilitiesOf")) {
            (Some(d), _) => {
                // Java does not look at the zones for a defined card
                r.get("GainsAbilitiesOfZones");
                Some(CopiedFrom::Defined(self.defined(d)?))
            }
            (None, Some(f)) => Some(CopiedFrom::Cards(self.filter(f)?, copied_from()?)),
            (None, None) => None,
        };
        let (defined, theirs) = (r.get("GainsAbilitiesOfDefined"), r.get("GainsAbilitiesOf"));
        let triggers = r.get("GainsTriggerAbsOf");
        let copies = if defined.or(theirs).or(triggers).is_none() {
            None
        } else {
            if let (Some(f), Some(_)) =
                (defined.or(theirs), triggers.filter(|t| defined.is_some() || theirs.is_some_and(|f| f != *t)))
            {
                return Err(r.bad("GainsAbilitiesOf", f));
            }
            let valid = || r.get("GainsValidAbilities").into_iter().flat_map(|v| v.split(','));
            let conversion = |how| SpendAs::read(how).ok_or_else(|| r.bad("ManaConversion", how));
            Some(CopiedAbilities {
                of: match defined {
                    Some(d) => CopiedFrom::Defined(self.defined(d)?),
                    None => CopiedFrom::Cards(self.filter(theirs.or(triggers).unwrap_or_default())?, copied_from()?),
                },
                activated: match defined.or(theirs) {
                    Some(_) => Some(valid().map(|f| self.sa_filter(f)).collect::<Lowered<_>>()?),
                    None => None,
                },
                triggered: triggers.is_some(),
                limit: match r.get("GainsAbilitiesLimitPerTurn") {
                    None => None,
                    Some(n) => Some(n.parse().map_err(|_| r.bad("GainsAbilitiesLimitPerTurn", n))?),
                },
                spend_as: r.get("ManaConversion").map(conversion).transpose()?,
            })
        };
        let modifiers = Modifiers {
            name: match r.get("SetName") {
                Some("ChosenName") => None,
                name => name.map(Arc::from),
            },
            chosen_name: r.get("SetName") == Some("ChosenName"),
            chosen_words: match r.get("ChangeColorWordsTo") {
                None => false,
                Some("ChosenColor") => true,
                Some(color) => return Err(r.bad("ChangeColorWordsTo", color)),
            },
            creature_names: match r.get("AddNames") {
                None => false,
                Some("AllNonLegendaryCreatureNames") => true,
                Some(names) => return Err(r.bad("AddNames", names)),
            },
            text: match r.get("GainTextOf") {
                None => None,
                Some(of) => {
                    let (of, filter) = of.split_once('.').ok_or_else(|| r.bad("GainTextOf", of))?;
                    let mut gain = Gained::default();
                    for name in r.get("GainTextAbilities").into_iter().flat_map(|t| t.split(" & ")) {
                        self.gain_ability(name, &mut gain)?;
                    }
                    Some((self.defined(of)?, self.filter(filter)?, Arc::new(gain)))
                }
            },
            control: r.get("GainControl").map(|who| self.defined(who)).transpose()?,
            types: self.type_change(r, "AddType", "RemoveType", " & ")?,
            chosen_type: adds_chosen_type(r, "AddType", " & "),
            imprinted_types: r.peek("AddType") == Some("ImprintedCreatureType"),
            colors: match (r.get("SetColor"), r.get("AddColor")) {
                (Some(c), _) => Some(color_change(c, " & ", false)?),
                (None, Some(c)) => Some(color_change(c, " & ", true)?),
                (None, None) => None,
            },
            abilities,
            copies,
            stickers,
            shared: self.shared_keywords(r, "AddKeyword")?,
            by_number: match (r.get("CalcKeywordN"), r.peek("AddKeyword")) {
                (None, _) => None,
                // nothing that soulshift can find costs more than that
                (Some(n), Some("Soulshift:N")) => {
                    let each = (0..=20).map(|n| {
                        let gain = self.granted(&format!("Soulshift:{n}"))?.gain;
                        Ok(Arc::new(AbilityChange { gain, ..AbilityChange::default() }))
                    });
                    Some((self.amount(n)?, each.collect::<Lowered<_>>()?))
                }
                (Some(n), _) => return Err(r.bad("CalcKeywordN", n)),
            },
            set_power: amount("SetPower")?,
            set_toughness: amount("SetToughness")?,
            power: amount("AddPower")?,
            toughness: amount("AddToughness")?,
            hidden: {
                let more = r.get("AddHiddenKeyword").map_or(Ok(KwSet::EMPTY), hidden_keywords)?;
                if r.flag("LethalDamageByPower")? { more.with(Kw::DiesByPower) } else { more }
            },
            blocks: if r.flag("CanBlockAny")? {
                Some(Blocks::Any)
            } else {
                r.get("CanBlockAmount").map(|n| self.amount(n)).transpose()?.map(Blocks::More)
            },
            goad: r.flag("Goad")?,
            land_plays: match r.get("AdjustLandPlays") {
                None => None,
                Some("Unlimited") => Some(LandPlays::Any),
                Some(n) => Some(LandPlays::More(self.amount(n)?)),
            },
            untap_kinds: match r.get("AddKeyword").and_then(|k| k.strip_prefix("OnlyUntapChosen:")) {
                None => Vec::new(),
                Some(kinds) => kinds.split(',').map(str::to_owned).collect(),
            },
            untap_limit: match r.get("AddKeyword").and_then(|k| k.strip_prefix("UntapAdjust:")) {
                None => None,
                Some(text) => {
                    let (name, n) = text.split_once(':').unwrap_or_default();
                    let number = n.parse().map_err(|_| r.bad("AddKeyword", text))?;
                    Some(UntapLimit { name: name.to_owned(), kind: self.filter(name)?, number })
                }
            },
            votes: Votes {
                more: votes_of(r, "AdditionalVote")?,
                optional: votes_of(r, "AdditionalOptionalVote")?,
                controls: r.flag("ControlVote")?,
                villainous: votes_of(r, "AdditionalVillainousChoice")?,
            },
            declares_attackers: declarer(self, r, "DeclaresAttackers")?,
            declares_blockers: declarer(self, r, "DeclaresBlockers")?,
            searches: declarer(self, r, "ControlOpponentsSearchingLibrary")?,
            max_hand: match (r.get("SetMaxHandSize"), r.get("RaiseMaxHandSize")) {
                (None, None) => None,
                (Some("Unlimited"), None) => Some(MaxHand::Unlimited),
                (Some(n), None) => Some(MaxHand::Set(self.amount(n)?)),
                (None, Some(n)) => Some(MaxHand::Raise(self.amount(n)?)),
                (Some(n), Some(_)) => return Err(r.bad("SetMaxHandSize", n)),
            },
        };
        // a card that works out its own size in every zone would ask for that of itself
        let size = modifiers.set_power.iter().chain(&modifiers.set_toughness);
        if cda && size.into_iter().any(measures_size) {
            return Err("param Continuous size of cards in other zones".to_owned());
        }
        check_players(&affected, &modifiers)?;
        // A way to cast it has to be known before it is on the stack. Java: `GameActionUtil.getAlternativeCosts` puts a
        // copy there to look
        let ways = modifiers.abilities.iter().any(|a| a.gain.named.iter().any(|n| !n.gain.casting.ways.is_empty()));
        let (mut affected, mut affected_zones) = (affected, affected_zones);
        if ways && affected_zones == [Zone::Stack] {
            affected_zones.extend([Zone::Hand, Zone::Graveyard, Zone::Exile, Zone::Command, Zone::Library]);
            if let Affected::Filter(f) = &mut affected {
                f.0.iter_mut().for_each(|a| a.props.retain(|p| *p != (false, Prop::WasCast)));
            }
        }
        Ok(Static::Continuous { affected, modifiers: Box::new(modifiers), conditions, zones, affected_zones, cda })
    }

    /// Keywords out of a list that are only given if certain cards have them.
    pub(crate) fn shared_keywords(self, r: &Reader<'_>, key: &str) -> Lowered<Option<SharedKeywords>> {
        let Some(zones) = r.get("SharedKeywordsZone") else { return Ok(None) };
        let by = self.filter(r.get("SharedRestrictions").unwrap_or("Card"))?;
        let mut out =
            SharedKeywords { kws: KwSet::EMPTY, named: Vec::new(), colors: Vec::new(), by, zones: zone_list(zones)? };
        for name in r.need(key)?.split(" & ") {
            match evergreen(name) {
                Some(k) => out.kws = out.kws.with(k),
                None if matches!(name, "Protection" | "Landwalk") => {}
                None if name == "ProtectionColor" => {
                    for color in crate::effects::protect::COLORS {
                        out.colors.extend(self.granted(&format!("Protection from {color}"))?.gain.named);
                    }
                }
                None => return Err(format!("granted keyword {name} shared")),
            }
            // these come in many forms
            if matches!(name, "Protection" | "Landwalk" | "Hexproof") {
                out.named.push(name.to_owned());
            }
        }
        Ok(Some(out))
    }

    fn static_abilities(self, r: &Reader<'_>) -> Lowered<Option<Arc<AbilityChange>>> {
        // limits for players are no keywords here
        let shared = r.get("SharedKeywordsZone").is_some();
        let by_number = r.peek("CalcKeywordN").is_some();
        // nobody has noted anything while drafting here, so it is nothing that they give
        let drafted = r.get("FromDraftNotes").is_some();
        let keywords = r
            .get("AddKeyword")
            .filter(|_| !drafted)
            .filter(|k| !shared && !by_number && !k.starts_with("UntapAdjust:") && !k.starts_with("OnlyUntapChosen:"));
        // Java gives one for each mana value among those cards
        let each_value = "Protection from EachCMCAmongDefined";
        let values = r.get("KeywordDefined").map(|d| format!("Protection:Card.SharesCMCWith Valid {d}"));
        let keywords = keywords.map(|text| match &values {
            Some(values) => text.replace(each_value, values),
            None => text.to_owned(),
        });
        let granted = keywords.map(|text| self.granted(&text)).transpose()?.unwrap_or_default();
        if granted.hidden != KwSet::EMPTY || granted.switches > 0 {
            // Java looks for the text with "HIDDEN" in it
            return Err("value Continuous AddKeyword$ HIDDEN".to_owned());
        }
        let (lose_kws, lose_named) = lost_keywords(r.get("RemoveKeyword"))?;
        let mut change = AbilityChange {
            lose: match (r.flag("RemoveAllAbilities")?, r.flag("RemoveNonManaAbilities")?) {
                (true, _) => Losing::All,
                (false, true) => Losing::NonMana,
                (false, false) => Losing::Nothing,
            },
            lose_this: None,
            lose_kws,
            lose_named,
            cant_have: r.get("CantHaveKeyword").map_or(Ok(KwSet::EMPTY), plain_keywords)?,
            gain: granted.gain,
        };
        let names = |key: &str| r.get(key).into_iter().flat_map(|v| v.split(" & "));
        for name in names("AddAbility") {
            self.gain_ability(name, &mut change.gain)?;
        }
        for name in names("AddTrigger") {
            self.gain_trigger(name, &mut change.gain)?;
        }
        for name in names("AddStaticAbility") {
            self.gain_static(name, &mut change.gain)?;
        }
        for name in names("AddReplacementEffect") {
            self.gain_replacement(name, &mut change.gain)?;
        }
        // whatever uses them has been translated together with them
        // and nothing happens if there is no such thing. Java: `StaticAbilityContinuous`
        r.get("AddSVar");
        Ok((change != AbilityChange::default()).then(|| Arc::new(change)))
    }

    /// `AddType`, `RemoveCreatureTypes` and the like.
    pub(crate) fn type_change(
        self,
        r: &Reader<'_>,
        add: &str,
        remove: &str,
        separator: &str,
    ) -> Lowered<Option<Arc<TypeChange>>> {
        let mut change = TypeChange::new(self.types);
        let names = |key: &str| r.get(key).into_iter().flat_map(|v| v.split(separator));
        let chosen = adds_chosen_type(r, add, separator);
        for name in names(add) {
            match name.trim() {
                // see `Game::with_chosen_type`
                "ChosenType" | "ChosenType2" => {}
                // see `Modifiers::imprinted_types`
                "ImprintedCreatureType" if add == "AddType" => {}
                "AllBasicLandType" => {
                    ["Plains", "Island", "Swamp", "Mountain", "Forest"].iter().for_each(|t| change.add.add(t));
                }
                "AllNonBasicLandType" => self.types.special_lands().into_iter().for_each(|t| change.add.add(t)),
                name if self.type_or_color(name).is_some() && Colors::from_name(name).is_none() => change.add.add(name),
                // Subversive Acolyte's script has `Human Cleric` where a comma belongs. Java takes that for one type and
                // forgets it, as no list has it (`CardType.addAll`). The card says "becomes a Human Cleric"
                name if name.contains(' ') && name.split(' ').all(|t| self.types.contains(t)) => {
                    name.split(' ').for_each(|t| change.add.add(t));
                    change.joined = true;
                }
                name => return Err(r.bad(add, name)),
            }
        }
        for name in names(remove) {
            match name.trim() {
                name if self.type_or_color(name).is_some() => change.remove.add(name),
                name => return Err(r.bad(remove, name)),
            }
        }
        change.every_creature = r.flag("AddAllCreatureTypes")?;
        change.clear = Cleared {
            supertypes: r.flag("RemoveSuperTypes")?,
            core: r.flag("RemoveCardTypes")?,
            subtypes: r.flag("RemoveSubTypes")?,
            lands: r.flag("RemoveLandTypes")?,
            creatures: r.flag("RemoveCreatureTypes")?,
            artifacts: r.flag("RemoveArtifactTypes")?,
            enchantments: r.flag("RemoveEnchantmentTypes")?,
        };
        let later = chosen.is_some() || r.peek(add) == Some("ImprintedCreatureType");
        Ok((later || change != TypeChange::new(self.types)).then(|| Arc::new(change)))
    }

    // --- giving abilities ---

    /// `Flying & Protection from red`
    pub(crate) fn granted(self, text: &str) -> Lowered<Granted> {
        let mut out = Granted::default();
        for name in text.split(" & ").map(str::trim).filter(|k| !k.is_empty()) {
            if let Some(hidden) = name.strip_prefix("HIDDEN ") {
                if hidden == "CARDNAME's power and toughness are switched" {
                    out.switches += 1;
                } else {
                    out.hidden = out.hidden.union(hidden_keywords(hidden)?);
                }
                continue;
            }
            // Bludgeon Brawl: X is the mana value of whatever gets it
            if name == "Equip:X:::XAlternative$ Number$ConvertedManaCost" {
                let mut equip = self.granted("Equip:X")?.gain;
                for a in equip.named.iter_mut().flat_map(|n| &mut n.gain.activated) {
                    Arc::make_mut(a).cost.x = Some(Amount::Count(Box::new(Count::SourceManaValue)));
                }
                out.gain.add(equip);
                continue;
            }
            // "its mana cost" is a different one for every card that gets it
            let own_mana = name.contains(OWN_MANA);
            let plain = name.replace(&format!("{OWN_MANA} "), "").replace(OWN_MANA, "0");
            let line = KeywordLine::parse(&plain).map_err(|e| format!("granted keyword {e}"))?;
            let mut more = self.gained(|l, rules| l.named_keyword(&line, rules)).map_err(|m| format!("granted {m}"))?;
            if own_mana && !more.costs_own_mana() {
                return Err(format!("granted keyword {name}"));
            }
            out.gain.add(more);
        }
        Ok(out)
    }

    pub(crate) fn gain_ability(self, name: &str, gain: &mut Gained) -> Lowered<()> {
        let here = self.svar(name).map_or(0, |s| std::ptr::from_ref(s).addr());
        match self.svar(name) {
            Some(SVar::Ability(a)) if a.kind == AbilityKind::Activated => {
                let mut gained = self.gained(|l, rules| Self { inside: here, ..l }.ability(a, rules))?;
                for a in gained.activated.iter_mut().filter(asks_for_giver) {
                    Arc::make_mut(a).giver = Some(GIVER);
                }
                gain.add(gained);
                Ok(())
            }
            _ => Err(format!("sub-ability {name}")),
        }
    }

    pub(crate) fn gain_trigger(self, name: &str, gain: &mut Gained) -> Lowered<()> {
        let here = self.svar(name).map_or(0, |s| std::ptr::from_ref(s).addr());
        match self.svar(name) {
            Some(SVar::Trigger(t)) => {
                let mut trigger = Self { inside: here, ..self.giving()? }.trigger(t)?;
                trigger.giver = asks_for_giver(&trigger).then_some(GIVER);
                gain.triggers.push(Arc::new(trigger));
                Ok(())
            }
            _ => Err(format!("sub-ability {name}")),
        }
    }

    pub(crate) fn gain_static(self, name: &str, gain: &mut Gained) -> Lowered<()> {
        match self.svar(name) {
            Some(SVar::Static(s)) => {
                // even if an effect in the command zone gives it, it works where the card is that gets it
                let inside = Self { in_effect: false, ..self.giving()? };
                gain.statics.extend(inside.static_ability(s)?.into_iter().map(Arc::new));
                Ok(())
            }
            _ => Err(format!("sub-ability {name}")),
        }
    }

    pub(crate) fn gain_replacement(self, name: &str, gain: &mut Gained) -> Lowered<()> {
        match self.svar(name) {
            Some(SVar::Replacement(r)) => {
                gain.replacements.push(Arc::new(self.giving()?.replacement(r)?));
                Ok(())
            }
            _ => Err(format!("sub-ability {name}")),
        }
    }

    /// What something would add to a card that has nothing yet.
    fn gained(self, add: impl FnOnce(Self, &mut CardRules) -> Lowered<()>) -> Lowered<Gained> {
        let mut rules = self.blank();
        add(self.giving()?, &mut rules)?;
        let (kws, named) = (std::mem::take(&mut rules.kws), std::mem::take(&mut rules.named));
        let (activated, triggers) = (std::mem::take(&mut rules.activated), std::mem::take(&mut rules.triggers));
        let statics = std::mem::take(&mut rules.statics);
        let replacements = std::mem::take(&mut rules.replacements);
        let casting = Casting::take(&mut rules);
        // what an Aura does as a spell does not matter for one that already is a permanent
        if casting.enchant.is_some() {
            rules.spell = None;
        }
        // whatever else it would add has no place in `Gained`
        if rules != self.blank() {
            return Err("ability that only matters before it is on the battlefield".to_owned());
        }
        Ok(match named.into_iter().next() {
            // what belongs to a keyword is listed with it
            Some(named) => Gained { kws, named: vec![named], ..Gained::default() },
            None => Gained {
                kws,
                named: Vec::new(),
                activated,
                triggers,
                statics,
                replacements,
                casting,
                borrowed: Vec::new(),
            },
        })
    }

    /// A keyword, remembering which abilities belong to it.
    pub(crate) fn named_keyword(self, k: &KeywordLine, rules: &mut CardRules) -> Lowered<()> {
        let before =
            (rules.activated.len(), rules.triggers.len(), rules.statics.len(), rules.kws, rules.replacements.len());
        let had = Casting::take(rules);
        let read = self.keyword(k, rules);
        let added = Casting::take(rules);
        had.add_to(rules);
        added.add_to(rules);
        read?;
        let gain = Gained {
            kws: KwSet::EMPTY,
            named: Vec::new(),
            activated: rules.activated[before.0..].to_vec(),
            triggers: rules.triggers[before.1..].to_vec(),
            statics: rules.statics[before.2..].to_vec(),
            casting: added,
            replacements: rules.replacements[before.4..].to_vec(),
            borrowed: Vec::new(),
        };
        if gain != Gained::default() || rules.kws == before.3 && evergreen(&k.raw).is_none() {
            let redundant = k.keyword.is_some_and(|k| k.is_redundant());
            rules.named.push(Named { name: k.raw.as_str().into(), redundant, gain });
        }
        Ok(())
    }

    // --- durations ---

    pub(crate) fn duration(self, r: &Reader<'_>) -> Lowered<Duration> {
        self.duration_of(r, "Duration")
    }

    pub(crate) fn duration_of(self, r: &Reader<'_>, key: &str) -> Lowered<Duration> {
        Ok(match r.get(key) {
            None => Duration::EndOfTurn,
            Some("Permanent") => Duration::Permanent,
            Some("Perpetual") => Duration::Perpetual,
            Some("UntilEndOfCombat") => Duration::EndOfCombat,
            Some("UntilNextEndStep") => Duration::NextEndStep,
            Some("EndOfTurn" | "UntilEndOfTurn" | "End of Turn") => Duration::EndOfTurn,
            Some("UntilYourNextTurn") => Duration::YourNextTurn,
            Some("UntilYourNextUpkeep") => Duration::YourNextUpkeep,
            Some("UntilYourNextEndStep") => Duration::YourNextEndStep,
            Some("UntilTheEndOfYourNextTurn") => Duration::EndOfYourNextTurn,
            Some("UntilTheEndOfYourNextUntap") => Duration::EndOfYourNextUntap,
            Some("UntilTheEndOfYourNextUpkeep") => Duration::EndOfYourNextUpkeep,
            Some("UntilFacedown") => Duration::FaceUp,
            Some("ThisTurnAndNextTurn") => Duration::EndOfNextTurn,
            Some("UntilHostLeavesPlay") => Duration::HostLeaves,
            Some("AsLongAsInPlay") => Duration::WhileThere,
            Some("UntilHostLeavesPlayOrEndOfCombat") => Duration::HostLeavesOrEndOfCombat,
            Some("UntilHostLeavesPlayOrEOT") => Duration::HostLeavesOrEndOfTurn,
            Some("UntilLoseControlOfHost") => Duration::ControlLost,
            Some("AsLongAsControl") => Duration::WhileControlled,
            Some("UntilUntaps") => Duration::WhileTapped,
            Some("UntilStateBasedActionChecked") => Duration::StateActions,
            Some("UntilAnimatedFaceup") if r.what() == "Animate" => Duration::WhileFaceDown,
            Some("UntilTargetedUntaps") => Duration::WhileTargetTapped,
            Some("UntilEndOfCombatYourNextTurn") => Duration::EndOfCombatYourNextTurn,
            Some("UntilUnattached") => Duration::WhileAttached,
            Some(d) => return Err(r.bad(key, d)),
        })
    }
}

impl Gained {
    /// Adds the mana cost of the card to the costs of the one keyword this is. False if it has none.
    fn costs_own_mana(&mut self) -> bool {
        let [Named { gain, .. }] = &mut self.named[..] else { return false };
        for w in &mut gain.casting.ways {
            Arc::make_mut(w).pays = Pays::Same;
        }
        for a in &mut gain.activated {
            Arc::make_mut(a).cost.own_mana = true;
        }
        if let Some(plot) = &mut gain.casting.plot {
            plot.own_mana = true;
        }
        for (_, cost) in &mut gain.casting.optional {
            cost.own_mana = true;
        }
        if let Some((cost, _)) = &mut gain.casting.turn_up {
            // only this, and not what it costs face down
            cost.own_mana = true;
            gain.casting.ways.iter_mut().for_each(|w| Arc::make_mut(w).pays = Pays::Only);
            return true;
        }
        if let Some((cost, _)) = &mut gain.casting.mummy {
            cost.own_mana = true;
            return true;
        }
        let others = gain.casting.madness.is_some() || !gain.casting.miracle.is_empty();
        !others && (!gain.casting.ways.is_empty() || !gain.activated.is_empty() || !gain.casting.optional.is_empty())
    }

    pub(crate) fn add(&mut self, more: Self) {
        self.kws = self.kws.union(more.kws);
        self.named.extend(more.named);
        self.activated.extend(more.activated);
        self.triggers.extend(more.triggers);
        self.statics.extend(more.statics);
        self.casting.add(more.casting);
        self.replacements.extend(more.replacements);
        self.borrowed.extend(more.borrowed);
    }
}

/// Whether these are all keywords that mean something for a player.
pub(crate) fn fits_player(a: &AbilityChange) -> bool {
    // a player can have flying in Java, and nothing ever asks for it
    let known = KwSet::EMPTY
        .with(Kw::Hexproof)
        .with(Kw::Shroud)
        .with(Kw::Flying)
        .with(Kw::AssignsDamageOfAttackers)
        .with(Kw::PaysLifeForBlack)
        .with(Kw::Piracy)
        .with(Kw::ShamansTrance);
    let safe =
        AbilityChange { gain: Gained { named: a.gain.named.clone(), ..Gained::default() }, ..Default::default() };
    a.gain.kws.without(known) == KwSet::EMPTY
        && (*a == AbilityChange::keywords(a.gain.kws) || *a == safe && only_protects(a))
}

/// Whether it gives protection from something, and nothing but that with a name.
fn only_protects(a: &AbilityChange) -> bool {
    !a.gain.named.is_empty() && a.gain.protections().count() == a.gain.named.len()
}

fn votes_of(r: &Reader<'_>, key: &str) -> Lowered<i32> {
    r.get(key).map_or(Ok(0), |n| n.parse().map_err(|_| r.bad(key, n)))
}

fn declarer(l: Lower<'_>, r: &Reader<'_>, key: &str) -> Lowered<Option<Defined>> {
    r.get(key).map(|d| if d == "AttackingPlayer" { Ok(Defined::ActivePlayer) } else { l.defined(d) }).transpose()
}

/// Players can only have some of what cards can, and the other way round.
fn check_players(affected: &Affected, m: &Modifiers) -> Lowered<()> {
    let is_player = |a: &Alternative| matches!(a.base, Base::Player | Base::You | Base::Opponent);
    let players = match affected {
        Affected::Filter(f) => f.0.iter().any(is_player),
        _ => false,
    };
    if !players {
        let for_player = m.max_hand.is_some()
            || m.land_plays.is_some()
            || m.untap_limit.is_some()
            || !m.untap_kinds.is_empty()
            || m.votes != Votes::default()
            || m.declares_attackers.is_some()
            || m.declares_blockers.is_some()
            || m.searches.is_some();
        return if for_player { Err("static for a player about a card".to_owned()) } else { Ok(()) };
    }
    if m.abilities.as_ref().is_some_and(|a| !fits_player(a)) {
        return Err("granted keyword to a player".to_owned());
    }
    let rest = Modifiers {
        abilities: None,
        max_hand: None,
        land_plays: None,
        untap_limit: None,
        untap_kinds: Vec::new(),
        votes: Votes::default(),
        declares_attackers: None,
        declares_blockers: None,
        searches: None,
        ..m.clone()
    };
    if rest == Modifiers::default() { Ok(()) } else { Err("static change to a player".to_owned()) }
}

/// Keywords that something loses: those that are only a yes or no, and how the others begin.
pub(crate) fn lost_keywords(text: Option<&str>) -> Lowered<(KwSet, Vec<String>)> {
    let (mut flags, mut names) = (KwSet::EMPTY, Vec::new());
    for name in text.into_iter().flat_map(|t| t.split(" & ")) {
        match (evergreen(name), KeywordLine::split(name).0) {
            (Some(flag), _) => flags = flags.with(flag),
            (None, Some(_)) => {}
            (None, None) if crate::protection::prevention(name).is_some() => {}
            (None, None) => return Err(format!("removed keyword {name}")),
        }
        names.push(name.to_owned());
    }
    Ok((flags, names))
}

/// Keywords that are only a yes or no.
pub(crate) fn plain_keywords(text: &str) -> Lowered<KwSet> {
    text.split(" & ").try_fold(KwSet::EMPTY, |set, name| {
        Ok(set.with(evergreen(name).ok_or_else(|| format!("removed keyword {name}"))?))
    })
}

/// Rules that Java keeps as text which is not a keyword.
pub(crate) fn hidden_keywords(text: &str) -> Lowered<KwSet> {
    text.split(" & ").try_fold(KwSet::EMPTY, |set, name| {
        Ok(set.union(special_flags(name).ok_or_else(|| format!("granted keyword HIDDEN {name}"))?))
    })
}

/// `Red & White`, `All`
/// `SetColor$` and the like.
pub(crate) fn color_change(text: &str, separator: &str, add: bool) -> Lowered<ColorChange> {
    let chosen = text == "ChosenColor";
    let colors = match text {
        "ChosenColor" => Colors::NONE,
        text => colors(text, separator)?,
    };
    Ok(ColorChange { colors, add, chosen })
}

/// Whether one of the types to add is one that the source has chosen, and whether it is the second of those.
pub(crate) fn adds_chosen_type(r: &Reader<'_>, key: &str, separator: &str) -> Option<bool> {
    let adds = |name: &str| r.peek(key).is_some_and(|v| v.split(separator).any(|t| t.trim() == name));
    if adds("ChosenType2") { Some(true) } else { adds("ChosenType").then_some(false) }
}

pub(crate) fn colors(text: &str, separator: &str) -> Lowered<Colors> {
    text.split(separator).map(str::trim).try_fold(Colors::NONE, |all, name| {
        Colors::from_name(name).map(|c| all.union(c)).ok_or_else(|| format!("color {name}"))
    })
}

fn zone_list(text: &str) -> Lowered<Vec<Zone>> {
    if text == "All" {
        // Java: `ZoneType.listValueOf`
        return Ok(vec![
            Zone::Battlefield,
            Zone::Hand,
            Zone::Library,
            Zone::Graveyard,
            Zone::Exile,
            Zone::Stack,
            Zone::Command,
        ]);
    }
    text.split(',').map(zone).collect()
}
