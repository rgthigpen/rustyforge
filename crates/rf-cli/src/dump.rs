//! Every parsed value as `file<TAB>face<TAB>field<TAB>value`.
//!
//! `tools/parity/Dump.java` writes the same lines using Forge's own parser; the two must match.

use std::io::{self, Write};

use rf_cards::ability::{Ability, Replacement, SVar, StaticAbility, Trigger};
use rf_cards::compile::Face;
use rf_cards::cost::{Cost, CostKind, CostPart};
use rf_cards::db::CardDb;
use rf_cards::params::Params;
use rf_cards::script::{FaceSlot, RawFace};

pub fn write(folder: &str, db: &CardDb, out: &mut impl Write) -> io::Result<()> {
    for entry in &db.entries {
        let file = format!("{folder}/{}", entry.path.display());
        writeln!(out, "{file}\t-\tlayout\t{:?}", entry.card.layout)?;
        for (slot, raw) in entry.raw.faces.iter().enumerate() {
            match raw {
                Some(FaceSlot::CopyOf(name)) => writeln!(out, "{file}\t{slot}\tcopy\t{name}")?,
                Some(FaceSlot::Face(raw)) => {
                    let Some(face) = entry.card.face(slot) else { continue };
                    write_face(&format!("{file}\t{slot}"), raw, face, out)?;
                    for ((name, raw_variant), (_, variant)) in raw.variants.iter().zip(&face.variants) {
                        let raw = raw.complete_variant(raw_variant);
                        write_face(&format!("{file}\t{slot}.{name}"), &raw, variant, out)?;
                    }
                }
                None => {}
            }
        }
    }
    Ok(())
}

fn write_face(at: &str, raw: &RawFace, f: &Face, out: &mut impl Write) -> io::Result<()> {
    let names = |n: Vec<&str>| n.join(",");
    writeln!(out, "{at}\tname\t{}", f.name)?;
    let mana = f.mana_cost.as_ref().map_or_else(|| "no cost".to_owned(), ToString::to_string);
    writeln!(out, "{at}\tmana\t{mana}")?;
    writeln!(out, "{at}\tmanavalue\t{}", f.mana_cost.as_ref().map_or(0, |m| m.mana_value()))?;
    writeln!(out, "{at}\tcolors\t{}", f.colors.0)?;
    writeln!(
        out,
        "{at}\ttypes\t{};{};{}",
        names(f.types.supertypes.iter().map(|t| t.name()).collect()),
        names(f.types.core.iter().map(|t| t.name()).collect()),
        names(f.types.subtypes.iter().map(String::as_str).collect()),
    )?;
    if let (Some(p), Some(t)) = (&f.power, &f.toughness) {
        writeln!(out, "{at}\tpt\t{}/{} {}/{}", p.text, t.text, p.base, t.base)?;
    }
    writeln!(out, "{at}\tloyalty\t{}", f.loyalty.as_deref().unwrap_or_default())?;
    writeln!(out, "{at}\tdefense\t{}", f.defense.as_deref().unwrap_or_default())?;
    writeln!(out, "{at}\ttext\t{}", f.text)?;
    if f.flavor_name.is_none() {
        writeln!(out, "{at}\toracle\t{}", f.oracle)?;
    }
    for (i, k) in f.keywords.iter().enumerate() {
        match k.keyword {
            Some(name) => writeln!(out, "{at}\tK{i}\t{name}|{}", k.details)?,
            None => writeln!(out, "{at}\tK{i}\t?|{}", k.raw)?,
        }
    }
    for (i, a) in f.abilities.iter().enumerate() {
        write_ability(&format!("{at}\tA{i}"), a, out)?;
    }
    for (i, t) in f.triggers.iter().enumerate() {
        write_trigger(&format!("{at}\tT{i}"), t, out)?;
    }
    for (i, s) in f.statics.iter().enumerate() {
        write_static(&format!("{at}\tS{i}"), s, out)?;
    }
    for (i, r) in f.replacements.iter().enumerate() {
        write_replacement(&format!("{at}\tR{i}"), r, out)?;
    }
    for (name, svar) in f.svars.iter() {
        let at = format!("{at}\tSVar:{name}");
        match svar {
            SVar::Ability(a) => write_ability(&at, a, out)?,
            SVar::Trigger(t) => write_trigger(&at, t, out)?,
            SVar::Static(s) => write_static(&at, s, out)?,
            SVar::Replacement(r) => write_replacement(&at, r, out)?,
            SVar::Number(_) | SVar::Expr(_) | SVar::Text(_) => {
                writeln!(out, "{at}\t{}", raw.svars.get(name).map_or("", |(_, l)| l.text.as_str()))?;
            }
        }
    }
    Ok(())
}

fn write_ability(at: &str, a: &Ability, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "{at}\t{} {}|{}", a.kind.prefix(), a.api, params(&a.params))?;
    if let Some(c) = &a.cost {
        writeln!(out, "{at}.cost\t{}", cost(c))?;
    }
    Ok(())
}

fn write_trigger(at: &str, t: &Trigger, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "{at}\tT {}|{}", t.mode, params(&t.params))
}

fn write_static(at: &str, s: &StaticAbility, out: &mut impl Write) -> io::Result<()> {
    let mut modes: Vec<_> = s.modes.iter().map(|m| m.name()).collect();
    modes.sort_unstable();
    writeln!(out, "{at}\tS {}|{}", modes.join(","), params(&s.params))
}

fn write_replacement(at: &str, r: &Replacement, out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "{at}\tR {}|{}", r.event, params(&r.params))
}

fn params(p: &Params) -> String {
    let mut pairs: Vec<_> = p.iter().map(|(k, v)| format!("{}={v}", k.to_ascii_lowercase())).collect();
    pairs.sort_unstable();
    pairs.join("|")
}

fn cost(c: &Cost) -> String {
    let mut parts: Vec<_> = c.parts.iter().map(java_part).collect();
    if let Some(m) = c.waterbend.as_ref().or(c.mana.as_ref()) {
        parts.push(format!("mana {m}"));
    }
    if c.mandatory {
        parts.push("mandatory".to_owned());
    }
    parts.sort_unstable();
    parts.join(" ; ")
}

/// A cost part as Forge stores it: class, amount, type and description.
fn java_part(p: &CostPart) -> String {
    use CostKind as K;
    let arg = |i| p.arg(i).unwrap_or("null").to_owned();
    let class = match p.kind {
        K::Tap => "Tap",
        K::Untap => "Untap",
        K::Forage => "Forage",
        K::PromiseGift => "PromiseGift",
        K::TapType => "TapType",
        K::UntapType => "UntapType",
        K::SubCounter => "RemoveCounter",
        K::RemoveAnyCounter => "RemoveAnyCounter",
        K::AddCounter => "PutCounter",
        K::AddCounterYou => "PutCounterYou",
        K::PayLife => "PayLife",
        K::PayEnergy => "PayEnergy",
        K::PayShards => "PayShards",
        K::GainLife => "GainLife",
        K::GainControl => "GainControl",
        K::Unattach => "Unattach",
        K::ChooseColor => "ChooseColor",
        K::ChooseCreatureType => "ChooseCreatureType",
        K::DamageYou => "Damage",
        K::Mill => "Mill",
        K::FlipCoin => "FlipCoin",
        K::RollDice => "RollDice",
        K::RemoveStoredRoll => "RemoveStoredRoll",
        K::Discard => "Discard",
        K::AddMana => "AddMana",
        K::Sacrifice => "Sacrifice",
        K::Exile
        | K::ExileFromHand
        | K::ExileFromGrave
        | K::ExileFromTop
        | K::ExileAnyGrave
        | K::ExileSameGrave
        | K::ExileCtrlOrGrave => "Exile",
        K::ExileFromStack => "ExileFromStack",
        K::ExiledMoveToGrave => "ExiledMoveToGrave",
        K::Return => "Return",
        K::ChooseCard | K::Reveal | K::RevealFromExile | K::RevealOrChoose => "Reveal",
        K::RevealChosen => "RevealChosen",
        K::Behold => "Behold",
        K::BeholdExile => "BeholdExile",
        K::Draw => "Draw",
        K::PutCardToLibFromHand
        | K::PutCardToLibFromGrave
        | K::PutCardToLibFromSameGrave
        | K::PutCardToLibFromBattlefield => "PutCardToLib",
        K::Exert => "Exert",
        K::Enlist => "Enlist",
        K::CollectEvidence => "CollectEvidence",
        K::Blight => "Blight",
        K::Teamwork => "Teamwork",
    };
    let card = || "Card".to_owned();
    let null = || "null".to_owned();
    let (amount, what, description) = match p.kind {
        K::Tap | K::Untap | K::Forage | K::PromiseGift => ("1".to_owned(), card(), null()),
        K::SubCounter | K::AddCounter => (arg(0), p.arg(2).unwrap_or("CARDNAME").to_owned(), arg(3)),
        K::RemoveAnyCounter
        | K::PutCardToLibFromHand
        | K::PutCardToLibFromGrave
        | K::PutCardToLibFromSameGrave
        | K::PutCardToLibFromBattlefield => (arg(0), arg(2), arg(3)),
        K::RollDice => (arg(0), arg(1), arg(3)),
        K::RemoveStoredRoll => (p.arg(3).unwrap_or("1").to_owned(), arg(1), arg(5)),
        K::PayLife => (arg(0), "card".to_owned(), arg(1)),
        K::GainLife | K::Draw => (arg(0), arg(1), null()),
        K::Unattach | K::RevealChosen => ("1".to_owned(), arg(0), arg(1)),
        K::AddCounterYou
        | K::PayEnergy
        | K::PayShards
        | K::ChooseColor
        | K::ChooseCreatureType
        | K::DamageYou
        | K::Mill
        | K::FlipCoin
        | K::CollectEvidence => (arg(0), card(), null()),
        K::Blight => (arg(0), "Creature.YouCtrl".to_owned(), "a creature you control".to_owned()),
        K::Teamwork => ("Any".to_owned(), format!("Creature.YouCtrl+withTotalPowerGE{}", arg(0)), null()),
        _ => (arg(0), arg(1), arg(2)),
    };
    let amount = if amount == "X1+" { "X".to_owned() } else { amount };
    format!("{class}/{amount}/{what}/{description}")
}
