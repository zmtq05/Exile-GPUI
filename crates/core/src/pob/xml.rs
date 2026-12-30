//! Streaming PoB XML import. Ignored subtrees are still checked for unsafe XML,
//! but their contents and Import attributes are never retained.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::datapack::DataPack;
use crate::game::Game;
use crate::guide::Bandit;
use crate::ids::{AscendancyId, ClassId, GemId};

use super::milestones::schedule_trees;
use super::notes::without_colors;
use super::{MainGroup, Pob, PobError, PobGem, PobWarning, SkillGroup, SkillSet, TreeSpec, gems};

type FieldResult<T> = Result<T, &'static str>;

const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 65_536;
const MAX_GEMS: usize = 4_096;

#[derive(Clone, Copy)]
enum Scope {
    Root,
    Skills,
    Set(usize),
    Group(usize, usize),
    Tree,
    Ignored,
}

#[derive(Default)]
struct Document {
    build: Option<(ClassId, Option<AscendancyId>, Bandit)>,
    main_socket_group: Option<u32>,
    active_skill_set: Option<u32>,
    skill_sets: Vec<SkillSet>,
    /// Per set, the document position and `mainActiveSkill` of every kept group; removed PoE2
    /// groups still count toward the position.
    group_positions: Vec<Vec<(usize, usize)>>,
    /// Per set, every `Skill` element seen, kept or not.
    skill_counts: Vec<usize>,
    set_ids: BTreeSet<u32>,
    active_spec: Option<u32>,
    specs: Vec<TreeSpec>,
    warnings: Vec<PobWarning>,
    gem_count: usize,
    skills_seen: bool,
    tree_seen: bool,
    tree_offset: usize,
}

/// The build and note readers share the same document limits, roots and text decoding.
pub(super) fn walk_xml<S: Copy>(
    xml: &[u8],
    expected: Option<Game>,
    root: S,
    mut child: impl FnMut(&BytesStart<'_>, S, usize) -> FieldResult<S>,
    mut content: impl FnMut(S, &str),
) -> Result<Game, PobError> {
    let text = std::str::from_utf8(xml)
        .map_err(|error| xml_error(xml, error.valid_up_to(), "invalid UTF-8"))?;
    let invalid = if text.is_ascii() {
        text.bytes()
            .position(|byte| byte < b' ' && !xml_char(char::from(byte)))
    } else {
        text.find(|ch| !xml_char(ch))
    };
    if let Some(offset) = invalid {
        return Err(xml_error(xml, offset, "invalid XML character"));
    }
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().check_comments = true;
    let mut stack = Vec::new();
    let mut element_count = 0;
    let mut game = None;
    let mut declaration_seen = false;
    loop {
        let offset = reader.buffer_position() as usize;
        let event = reader
            .read_event()
            .map_err(|_| xml_error(xml, reader.error_position() as usize, "malformed XML"))?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(element) | Event::Empty(element) => {
                if stack.len() == MAX_DEPTH {
                    return Err(xml_error(xml, offset, "XML nesting limit exceeded"));
                }
                if element_count == MAX_ELEMENTS {
                    return Err(xml_error(xml, offset, "XML element limit exceeded"));
                }
                element_count += 1;
                let scope = if let Some(&parent) = stack.last() {
                    child(&element, parent, offset)
                } else if game.is_none() {
                    let root_game = match element.name().as_ref() {
                        "PathOfBuilding" => Game::Poe1,
                        "PathOfBuilding2" => Game::Poe2,
                        _ => return Err(xml_error(xml, offset, "expected a PoB root")),
                    };
                    if let Some(expected) = expected.filter(|&game| game != root_game) {
                        return Err(PobError::GameMismatch {
                            expected,
                            found: root_game,
                        });
                    }
                    game = Some(root_game);
                    attributes(&element, |_, _| Ok(())).map(|()| root)
                } else {
                    Err("expected a single PoB root")
                }
                .map_err(|reason| xml_error(xml, offset, reason))?;
                if !empty {
                    stack.push(scope);
                }
            }
            Event::End(_) => {
                if stack.pop().is_none() {
                    return Err(xml_error(xml, offset, "unexpected closing element"));
                }
            }
            Event::DocType(_) => {
                return Err(xml_error(xml, offset, "DTD is not allowed"));
            }
            Event::GeneralRef(reference) => {
                let character = reference
                    .resolve_char_ref()
                    .map_err(|_| xml_error(xml, offset, "invalid character reference"))?;
                let invalid = || xml_error(xml, offset, "custom entity is not allowed");
                let &scope = stack.last().ok_or_else(invalid)?;
                let mut bytes = [0; 4];
                let value: &str = match character {
                    Some(ch) if xml_char(ch) => ch.encode_utf8(&mut bytes),
                    Some(_) => return Err(invalid()),
                    None => quick_xml::escape::resolve_predefined_entity(&reference)
                        .ok_or_else(invalid)?,
                };
                content(scope, value);
            }
            Event::Text(text) => {
                if let Some(&scope) = stack.last() {
                    content(scope, text.as_ref());
                } else if !text
                    .as_ref()
                    .bytes()
                    .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
                {
                    return Err(xml_error(xml, offset, "text outside root"));
                }
            }
            Event::CData(data) => {
                let &scope = stack
                    .last()
                    .ok_or_else(|| xml_error(xml, offset, "CDATA outside root"))?;
                content(scope, data.as_ref());
            }
            Event::Decl(_) => {
                if offset != 0 || game.is_some() || declaration_seen {
                    return Err(xml_error(xml, offset, "misplaced XML declaration"));
                }
                declaration_seen = true;
            }
            Event::Eof => break,
            Event::Comment(_) | Event::PI(_) => {}
        }
    }
    game.filter(|_| stack.is_empty())
        .ok_or_else(|| xml_error(xml, xml.len(), "incomplete document"))
}

/// Interpret supported fields without retaining private Import/Items/Notes data.
/// Every XML error stores only a static reason and a one-based source location.
pub fn parse_xml(xml: &[u8], pack: &DataPack) -> Result<Pob, PobError> {
    let mut document = Document::default();
    let game = walk_xml(
        xml,
        Some(pack.meta.game),
        Scope::Root,
        |element, parent, offset| document.element(element, parent, pack, offset),
        |_, _| {},
    )?;
    let main_group = document.main_group();
    let (class, ascendancy, bandit) = document
        .build
        .ok_or_else(|| xml_error(xml, xml.len(), "missing Build"))?;
    let active_spec = match document.active_spec {
        Some(active) => {
            let index = active
                .checked_sub(1)
                .and_then(|index| usize::try_from(index).ok())
                .filter(|&index| index < document.specs.len())
                .ok_or_else(|| xml_error(xml, document.tree_offset, "invalid activeSpec"))?;
            Some(index)
        }
        None => None,
    };
    if document.skill_sets.is_empty() {
        return Err(PobError::NoSkillSet);
    }
    schedule_trees(&mut document.specs, bandit, pack);
    Ok(Pob {
        game,
        class,
        ascendancy,
        bandit,
        active_skill_set: document.active_skill_set,
        main_group,
        skill_sets: document.skill_sets,
        active_spec,
        specs: document.specs,
        warnings: document.warnings,
    })
}

impl Document {
    /// `mainSocketGroup` is a one-based document position in the active set.
    /// An absent or out-of-range value, or one naming a removed group, gives `None`.
    fn main_group(&self) -> Option<MainGroup> {
        let position = usize::try_from(self.main_socket_group?.checked_sub(1)?).ok()?;
        let set = match self.active_skill_set {
            Some(id) => self.skill_sets.iter().position(|set| set.id == id)?,
            None => 0,
        };
        let (group, &(_, active_skill)) = self
            .group_positions
            .get(set)?
            .iter()
            .enumerate()
            .find(|(_, (kept, _))| *kept == position)?;
        Some(MainGroup {
            set,
            group,
            active_skill,
        })
    }

    fn element(
        &mut self,
        element: &BytesStart<'_>,
        parent: Scope,
        pack: &DataPack,
        offset: usize,
    ) -> FieldResult<Scope> {
        match (parent, element.name().as_ref()) {
            (Scope::Root, "Build") => {
                if self.build.is_some() {
                    return Err("duplicate Build");
                }
                let (class, ascendancy, bandit, main) = build(element, pack)?;
                self.build = Some((class, ascendancy, bandit));
                self.main_socket_group = main;
                Ok(Scope::Ignored)
            }
            (Scope::Root, "Skills") => {
                if self.skills_seen {
                    return Err("duplicate Skills");
                }
                self.skills_seen = true;
                attributes(element, |key, value| {
                    if key == "activeSkillSet" {
                        self.active_skill_set = Some(number(&value)?);
                    }
                    Ok(())
                })?;
                Ok(Scope::Skills)
            }
            (Scope::Skills, "SkillSet") => {
                let mut id = None;
                let mut title = String::new();
                attributes(element, |key, value| {
                    match key {
                        "id" => id = Some(number(&value)?),
                        "title" => title = without_colors(value),
                        _ => {}
                    }
                    Ok(())
                })?;
                let id = id.ok_or("missing SkillSet id")?;
                if !self.set_ids.insert(id) {
                    return Err("duplicate SkillSet id");
                }
                let index = self.skill_sets.len();
                self.skill_sets.push(SkillSet {
                    id,
                    title: title.into(),
                    groups: Vec::new(),
                });
                self.group_positions.push(Vec::new());
                self.skill_counts.push(0);
                Ok(Scope::Set(index))
            }
            (Scope::Set(set), "Skill") => {
                let mut group = SkillGroup {
                    enabled: pack.meta.game == Game::Poe1,
                    label: String::new(),
                    slot: None,
                    gems: Vec::new(),
                };
                let mut active = false;
                let mut removed = false;
                let mut active_skill = 1;
                attributes(element, |key, value| {
                    match key {
                        "enabled" => group.enabled = boolean(&value)?,
                        "active" if pack.meta.game == Game::Poe2 => active = boolean(&value)?,
                        "removed" if pack.meta.game == Game::Poe2 => removed = boolean(&value)?,
                        "label" => group.label = without_colors(value),
                        "slot" => group.slot = Some(value.into_owned()),
                        "mainActiveSkill" => {
                            active_skill = value.parse().ok().filter(|&n| n > 0).unwrap_or(1)
                        }
                        _ => {}
                    }
                    Ok(())
                })?;
                let position = self.skill_counts[set];
                self.skill_counts[set] += 1;
                if removed {
                    return Ok(Scope::Ignored);
                }
                group.enabled |= active;
                let groups = &mut self.skill_sets[set].groups;
                let index = groups.len();
                groups.push(group);
                self.group_positions[set].push((position, active_skill));
                Ok(Scope::Group(set, index))
            }
            (Scope::Group(set, group), "Gem") => {
                let mut name_spec = None;
                let mut xml_gem_id = None;
                let mut level = None;
                let mut enabled = true;
                attributes(element, |key, value| {
                    match key {
                        "nameSpec" => name_spec = Some(value.into_owned()),
                        "gemId" => xml_gem_id = Some(value.into_owned()),
                        "level" => level = value.parse::<u32>().ok().filter(|&level| level > 0),
                        "enabled" => enabled = boolean(&value)?,
                        _ => {}
                    }
                    Ok(())
                })?;
                // PoB saves unnamed slots when only their level or quality was edited.
                let unnamed = name_spec.as_deref() == Some("");
                if (unnamed && xml_gem_id.is_none())
                    || (pack.meta.game == Game::Poe2 && (unnamed || name_spec.is_none()))
                {
                    return Ok(Scope::Ignored);
                }
                if self.gem_count == MAX_GEMS {
                    return Err("Gem limit exceeded");
                }
                let name_spec = name_spec
                    .filter(|name| !name.is_empty())
                    .ok_or("missing nameSpec")?;
                let gem = if pack.meta.game == Game::Poe2 {
                    xml_gem_id
                        .as_deref()
                        .map(GemId::from)
                        .filter(|id| pack.gems.contains_key(id))
                } else {
                    None
                }
                .or_else(|| gems::resolve(&name_spec, pack))
                .or_else(|| {
                    let id = GemId::from(xml_gem_id.as_deref()?);
                    let base = &pack.names.gems.get(&id)?.en;
                    (gems::is_transfigured(pack.meta.game, &name_spec, base)
                        && pack.gems.contains_key(&id))
                    .then_some(id)
                });
                if gem.is_none() {
                    self.warnings.push(PobWarning {
                        name_spec: name_spec.clone(),
                    });
                }
                self.skill_sets[set].groups[group].gems.push(PobGem {
                    level,
                    name_spec,
                    xml_gem_id,
                    gem,
                    enabled,
                });
                self.gem_count += 1;
                Ok(Scope::Ignored)
            }
            (Scope::Root, "Tree") if pack.meta.game == Game::Poe1 => {
                if self.tree_seen {
                    return Err("duplicate Tree");
                }
                self.tree_seen = true;
                self.tree_offset = offset;
                attributes(element, |key, value| {
                    if key == "activeSpec" {
                        self.active_spec = Some(number(&value)?);
                    }
                    Ok(())
                })?;
                Ok(Scope::Tree)
            }
            (Scope::Tree, "Spec") => {
                self.specs.push(spec(element)?);
                Ok(Scope::Ignored)
            }
            _ => {
                attributes(element, |_, _| Ok(()))?;
                Ok(Scope::Ignored)
            }
        }
    }
}

type BuildFields = (ClassId, Option<AscendancyId>, Bandit, Option<u32>);

fn build(element: &BytesStart<'_>, pack: &DataPack) -> FieldResult<BuildFields> {
    let mut class_name = None;
    let mut main_socket_group = None;
    let mut ascendancy_name = None;
    let mut bandit = Bandit::None;
    attributes(element, |key, value| {
        match key {
            "className" => class_name = Some(value),
            "ascendClassName" => ascendancy_name = Some(value),
            // Display-only: a bad value hides the main skill instead of failing the import.
            "mainSocketGroup" => main_socket_group = value.parse().ok(),
            "bandit" if pack.meta.game == Game::Poe1 => {
                bandit = match value.as_ref() {
                    "None" => Bandit::None,
                    "Alira" => Bandit::Alira,
                    "Kraityn" => Bandit::Kraityn,
                    "Oak" => Bandit::Oak,
                    _ => return Err("unknown bandit"),
                };
            }
            _ => {}
        }
        Ok(())
    })?;
    let class_name = class_name.ok_or("missing className")?;
    let mut classes = pack
        .names
        .characters
        .iter()
        .filter(|(_, name)| name.en == class_name);
    let (class, _) = classes.next().ok_or("unknown class")?;
    if classes.next().is_some() {
        return Err("ambiguous class");
    }
    let ascendancy = match ascendancy_name.as_deref() {
        None | Some("" | "None") => None,
        Some(english) => {
            let mut matches = pack
                .names
                .ascendancies
                .iter()
                .filter(|(_, name)| name.en == english && name.character == *class);
            let (id, _) = matches
                .next()
                .ok_or("unknown ascendancy or class mismatch")?;
            if matches.next().is_some() {
                return Err("ambiguous ascendancy");
            }
            Some(id.clone())
        }
    };
    Ok((class.clone(), ascendancy, bandit, main_socket_group))
}

fn spec(element: &BytesStart<'_>) -> FieldResult<TreeSpec> {
    let mut title = String::new();
    let mut tree_version = String::new();
    let mut nodes = BTreeSet::new();
    let mut mastery_effects = BTreeMap::new();
    let mut class_id = None;
    let mut ascendancy_id = None;
    attributes(element, |key, value| {
        match key {
            "title" => title = without_colors(value),
            "treeVersion" => tree_version = value.into_owned(),
            "classId" => class_id = Some(number(&value)?),
            "ascendClassId" => ascendancy_id = Some(number(&value)?),
            "nodes" if !value.is_empty() => {
                for node in value.split(',') {
                    nodes.insert(number(node)?);
                }
            }
            "masteryEffects" => mastery_effects = masteries(&value)?,
            _ => {}
        }
        Ok(())
    })?;
    Ok(TreeSpec {
        title: title.into(),
        tree_version,
        nodes,
        mastery_effects,
        class_id: class_id.ok_or("missing classId")?,
        ascendancy_id: ascendancy_id.ok_or("missing ascendClassId")?,
        start_level: None,
    })
}

fn masteries(mut input: &str) -> FieldResult<BTreeMap<u32, u32>> {
    let mut effects = BTreeMap::new();
    while !input.is_empty() {
        let pair = input.strip_prefix('{').ok_or("invalid masteryEffects")?;
        let (pair, rest) = pair.split_once('}').ok_or("invalid masteryEffects")?;
        let (node, effect) = pair.split_once(',').ok_or("invalid masteryEffects")?;
        if effects.insert(number(node)?, number(effect)?).is_some() {
            return Err("duplicate mastery effect");
        }
        input = if rest.is_empty() {
            rest
        } else {
            let rest = rest.strip_prefix(',').ok_or("invalid masteryEffects")?;
            if rest.is_empty() {
                return Err("invalid masteryEffects");
            }
            rest
        };
    }
    Ok(effects)
}

fn number(input: &str) -> FieldResult<u32> {
    if input.is_empty() || !input.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("invalid unsigned integer");
    }
    input.parse().map_err(|_| "unsigned integer out of range")
}

fn boolean(input: &str) -> FieldResult<bool> {
    match input {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err("invalid enabled flag"),
    }
}

pub(super) fn attributes<'a>(
    element: &'a BytesStart<'_>,
    mut visit: impl FnMut(&str, Cow<'a, str>) -> FieldResult<()>,
) -> FieldResult<()> {
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|_| "malformed attribute")?;
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|_| "invalid attribute or custom entity")?;
        // walk_xml checked the source bytes. Recheck any characters introduced by normalization.
        if matches!(value, Cow::Owned(_)) && !value.chars().all(xml_char) {
            return Err("invalid attribute character");
        }
        visit(attribute.key.as_ref(), value)?;
    }
    Ok(())
}

fn xml_char(ch: char) -> bool {
    matches!(ch, '\t' | '\r' | '\n' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

fn xml_error(xml: &[u8], offset: usize, message: &'static str) -> PobError {
    let before = &xml[..offset.min(xml.len())];
    let mut line = 1usize;
    let mut start = 0;
    for (index, &byte) in before.iter().enumerate() {
        if byte == b'\r' || (byte == b'\n' && (index == 0 || before[index - 1] != b'\r')) {
            line += 1;
        }
        if matches!(byte, b'\r' | b'\n') {
            start = index + 1;
        }
    }
    let column = before[start..]
        .iter()
        .filter(|&&byte| byte & 0xc0 != 0x80)
        .count()
        + 1;
    PobError::Xml {
        line: u32::try_from(line).unwrap_or(u32::MAX),
        column: u32::try_from(column).unwrap_or(u32::MAX),
        message: message.to_owned(),
    }
}
