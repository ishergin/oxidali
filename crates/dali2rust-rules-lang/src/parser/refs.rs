use crate::cursor::Cursor;
use crate::lexer::{Pos, TokenKind};
use dali2rust_domain::dali::dev103::instance_type;
use dali2rust_domain::rooms::masters::MAX_MASTERS;
use dali2rust_domain::rooms::{FIRST_ROOM_ID, LAST_ROOM_ID, MAX_ROOM_NAME_BYTES};
use dali2rust_rules_model::limits::{
    MAX_GROUP_ID, MAX_INSTANCE_GROUP, MAX_INSTANCE_NUMBER, MAX_INSTANCE_TYPE, MAX_LAMP_ID, MAX_NAME_BYTES,
    MAX_SHORT_ADDRESS,
};
use dali2rust_rules_model::{
    CompileError, DeviceRef, GroupRef, InputDeviceRef, InputGroupSelector, InputRef,
    InputSelector, LampRef, LightTarget, ReadScope, RoomRef,
};

pub enum NameOrId {
    Name(String, Pos),
    Id(i64, Pos),
}

pub fn checked_name(c: &mut Cursor<'_>, what: &str) -> Result<(String, Pos), CompileError> {
    name_within(c, what, MAX_NAME_BYTES)
}

fn name_within(c: &mut Cursor<'_>, what: &str, max_bytes: usize) -> Result<(String, Pos), CompileError> {
    let (name, pos) = c.expect_string(what)?;
    if name.is_empty() {
        return Err(pos.err(format!("{what} must not be empty")));
    }
    if name.len() > max_bytes {
        return Err(pos.err(format!("{what} exceeds {max_bytes} bytes")));
    }
    Ok((name, pos))
}

pub fn room_ref(c: &mut Cursor<'_>) -> Result<RoomRef, CompileError> {
    name_or_number(c, "room", FIRST_ROOM_ID, LAST_ROOM_ID)
}

pub fn master_ref(c: &mut Cursor<'_>) -> Result<RoomRef, CompileError> {
    name_or_number(c, "master", 1, MAX_MASTERS as u8)
}

fn name_or_number(c: &mut Cursor<'_>, what: &str, first: u8, last: u8) -> Result<RoomRef, CompileError> {
    c.expect(&TokenKind::LParen, &format!("`(` after {what}"))?;
    let named = if matches!(c.peek().map(|t| &t.kind), Some(TokenKind::Int(_))) {
        let (number, _) = c.expect_int_in(what, i64::from(first), i64::from(last))?;
        RoomRef::Number(number as u8)
    } else {
        RoomRef::Name(name_within(c, &format!("{what} name"), MAX_ROOM_NAME_BYTES)?.0)
    };
    c.expect(&TokenKind::RParen, "`)`")?;
    Ok(named)
}

pub fn in_a_room(c: &mut Cursor<'_>) -> Result<Option<RoomRef>, CompileError> {
    if !c.accept_kw("in") {
        return Ok(None);
    }
    c.expect_kw("room")?;
    room_ref(c).map(Some)
}

fn name_or_id(c: &mut Cursor<'_>, what: &str) -> Result<NameOrId, CompileError> {
    let pos = c.here();
    match c.peek().map(|t| &t.kind) {
        Some(TokenKind::Str(_)) => {
            let (name, pos) = checked_name(c, what)?;
            Ok(NameOrId::Name(name, pos))
        }
        Some(TokenKind::Int(_)) => {
            let (id, pos) = c.expect_int(what)?;
            Ok(NameOrId::Id(id, pos))
        }
        _ => Err(pos.err(format!("expected {what} name or id"))),
    }
}

fn adapter_clause(c: &mut Cursor<'_>) -> Result<Option<u8>, CompileError> {
    if !c.accept(&TokenKind::Comma) {
        return Ok(None);
    }
    adapter_value(c).map(Some)
}

fn adapter_value(c: &mut Cursor<'_>) -> Result<u8, CompileError> {
    c.expect_kw("adapter")?;
    c.expect(&TokenKind::Assign, "`=` after adapter")?;
    let (value, pos) = c.expect_int_in("adapter", 0, 255)?;
    let adapter = value as u8;
    if !c.resolver.adapter_exists(adapter) {
        return Err(pos.err(format!("unknown adapter {adapter}")));
    }
    Ok(adapter)
}

fn scope_or_primary(c: &Cursor<'_>, explicit: Option<u8>) -> u8 {
    explicit.unwrap_or_else(|| c.resolver.primary_adapter())
}

pub fn pick_named<T: Copy>(
    candidates: &[T],
    adapter_of: fn(&T) -> u8,
    explicit: Option<u8>,
    (what, name): (&str, &str),
    pos: Pos,
) -> Result<T, CompileError> {
    let in_scope = |t: &&T| explicit.is_none_or(|adapter| adapter_of(t) == adapter);
    let scoped: Vec<T> = candidates.iter().filter(in_scope).copied().collect();
    match (scoped.as_slice(), candidates.first(), explicit) {
        ([one], _, _) => Ok(*one),
        ([], Some(other), Some(adapter)) => Err(pos.err(format!(
            "{what} \"{name}\" is on adapter {}, not {adapter}",
            adapter_of(other)
        ))),
        ([], _, _) => Err(pos.err(format!("unknown {what} \"{name}\""))),
        (many, _, _) => Err(pos.err(ambiguity(many, adapter_of, (what, name)))),
    }
}

fn ambiguity<T>(many: &[T], adapter_of: fn(&T) -> u8, (what, name): (&str, &str)) -> String {
    let spans_adapters = many.windows(2).any(|pair| adapter_of(&pair[0]) != adapter_of(&pair[1]));
    let hint = if spans_adapters {
        "; rename them apart or add adapter=N"
    } else {
        "; rename them apart"
    };
    format!("ambiguous {what} \"{name}\": {} targets share the name{hint}", many.len())
}

fn id_in_range(id: i64, pos: Pos, what: &str, max: u8) -> Result<u16, CompileError> {
    u16::try_from(id)
        .ok()
        .filter(|id| *id <= u16::from(max))
        .ok_or_else(|| pos.err(format!("{what} {id} out of range 0..={max}")))
}

pub fn lamp_ref(c: &mut Cursor<'_>) -> Result<LampRef, CompileError> {
    c.expect(&TokenKind::LParen, "`(` after lamp")?;
    let target = name_or_id(c, "lamp")?;
    let explicit = adapter_clause(c)?;
    c.expect(&TokenKind::RParen, "`)`")?;
    match target {
        NameOrId::Name(name, pos) => {
            let lamps = c.resolver.resolve_lamp(&name);
            pick_named(&lamps, |l| l.adapter_id, explicit, ("lamp", &name), pos)
        }
        NameOrId::Id(id, pos) => {
            let id = id_in_range(id, pos, "lamp id", MAX_LAMP_ID)?;
            Ok(LampRef { adapter_id: scope_or_primary(c, explicit), id })
        }
    }
}

pub const GROUP_SCOPES: &str = "cluster, local or reachable";

pub type ScopeAt = Option<(ReadScope, Pos)>;

pub fn scope_only_where_read(what: &str, pos: Pos) -> CompileError {
    pos.err(format!(
        "cluster, local and reachable apply only where a rule reads {what}'s state \
         (a trigger, a condition or a value); an action or an HCL target takes none"
    ))
}

pub fn read_scope_word(c: &mut Cursor<'_>, list: &str) -> Result<(ReadScope, Pos), CompileError> {
    let (word, pos) = c.expect_ident(list)?;
    let scope = ReadScope::ALL.into_iter().find(|scope| scope.name() == word);
    scope
        .map(|scope| (scope, pos))
        .ok_or_else(|| pos.err(format!("unknown reading \"{word}\": write {list}")))
}

pub fn put_scope(slot: &mut ScopeAt, scope: (ReadScope, Pos)) -> Result<(), CompileError> {
    if slot.is_some() {
        return Err(scope.1.err("the reading (cluster, local or reachable) given twice"));
    }
    *slot = Some(scope);
    Ok(())
}

fn group_tail(c: &mut Cursor<'_>) -> Result<(Option<u8>, ScopeAt), CompileError> {
    let (mut explicit, mut scope) = (None, None);
    while c.accept(&TokenKind::Comma) {
        if c.peek_kw("adapter") {
            let pos = c.here();
            if explicit.replace(adapter_value(c)?).is_some() {
                return Err(pos.err("adapter given twice"));
            }
        } else {
            put_scope(&mut scope, read_scope_word(c, GROUP_SCOPES)?)?;
        }
    }
    Ok((explicit, scope))
}

pub fn group_ref(c: &mut Cursor<'_>) -> Result<GroupRef, CompileError> {
    match group_args(c)? {
        (_, Some((_, pos))) => Err(scope_only_where_read("a group", pos)),
        (group, None) => Ok(group),
    }
}

pub fn group_read(c: &mut Cursor<'_>) -> Result<(GroupRef, ReadScope), CompileError> {
    let (group, scope) = group_args(c)?;
    Ok((group, scope.map_or(ReadScope::Cluster, |(scope, _)| scope)))
}

pub fn group_args(c: &mut Cursor<'_>) -> Result<(GroupRef, ScopeAt), CompileError> {
    c.expect(&TokenKind::LParen, "`(` after group")?;
    let target = name_or_id(c, "group")?;
    let (explicit, scope) = group_tail(c)?;
    c.expect(&TokenKind::RParen, "`)`")?;
    Ok((group_target(c, target, explicit)?, scope))
}

fn group_target(c: &Cursor<'_>, target: NameOrId, explicit: Option<u8>) -> Result<GroupRef, CompileError> {
    match target {
        NameOrId::Name(name, pos) => {
            let groups = c.resolver.resolve_group(&name);
            pick_named(&groups, |g| g.adapter_id, explicit, ("group", &name), pos)
        }
        NameOrId::Id(id, pos) => {
            let id = id_in_range(id, pos, "group id", MAX_GROUP_ID)?;
            Ok(GroupRef { adapter_id: scope_or_primary(c, explicit), id })
        }
    }
}

pub fn device_ref(c: &mut Cursor<'_>) -> Result<DeviceRef, CompileError> {
    c.expect(&TokenKind::LParen, "`(` after device")?;
    let target = name_or_id(c, "device")?;
    let explicit = adapter_clause(c)?;
    c.expect(&TokenKind::RParen, "`)`")?;
    match target {
        NameOrId::Name(name, pos) => {
            let devices = c.resolver.resolve_device(&name);
            pick_named(&devices, |d| d.adapter_id, explicit, ("device", &name), pos)
        }
        NameOrId::Id(id, pos) => {
            if !(0..=i64::from(MAX_SHORT_ADDRESS)).contains(&id) {
                return Err(pos.err(format!("short address {id} out of range 0..={MAX_SHORT_ADDRESS}")));
            }
            Ok(DeviceRef {
                adapter_id: scope_or_primary(c, explicit),
                short_address: id as u8,
            })
        }
    }
}

pub(crate) fn once<T>(slot: &mut Option<T>, value: T, key: &str, pos: Pos) -> Result<(), CompileError> {
    if slot.is_some() {
        return Err(pos.err(format!("{key} given twice")));
    }
    *slot = Some(value);
    Ok(())
}

#[derive(Default)]
struct InputArgs {
    dev: Option<NameOrId>,
    inst: Option<(i64, Pos)>,
    group: Option<(i64, Pos)>,
    instance_type: Option<(u8, Pos)>,
    adapter: Option<(u8, Pos)>,
    positionals: usize,
}

pub(crate) fn input_type_value(c: &mut Cursor<'_>) -> Result<u8, CompileError> {
    let pos = c.here();
    match c.peek().map(|t| &t.kind) {
        Some(TokenKind::Int(_)) => {
            let (v, _) = c.expect_int_in("instance type", 0, i64::from(MAX_INSTANCE_TYPE))?;
            Ok(v as u8)
        }
        Some(TokenKind::Ident(_)) => {
            let (word, pos) = c.expect_ident("instance type")?;
            match word.as_str() {
                "button" => Ok(instance_type::PUSH_BUTTON),
                "absolute" => Ok(instance_type::ABSOLUTE_INPUT),
                "occupancy" => Ok(instance_type::OCCUPANCY),
                "light" => Ok(instance_type::LIGHT_SENSOR),
                _ => Err(pos.err(format!("unknown instance type \"{word}\""))),
            }
        }
        _ => Err(pos.err("expected instance type")),
    }
}

fn input_named_arg(c: &mut Cursor<'_>, key: &str, pos: Pos, args: &mut InputArgs) -> Result<(), CompileError> {
    match key {
        "dev" => once(&mut args.dev, name_or_id(c, "input device")?, key, pos),
        "inst" => once(&mut args.inst, c.expect_int_in("inst", 0, i64::from(MAX_INSTANCE_NUMBER))?, key, pos),
        "group" => once(&mut args.group, c.expect_int_in("group", 0, i64::from(MAX_INSTANCE_GROUP))?, key, pos),
        "type" => {
            let at = c.here();
            once(&mut args.instance_type, (input_type_value(c)?, at), key, pos)
        }
        "adapter" => {
            let (value, at) = c.expect_int_in("adapter", 0, 255)?;
            if !c.resolver.adapter_exists(value as u8) {
                return Err(at.err(format!("unknown adapter {value}")));
            }
            once(&mut args.adapter, (value as u8, at), key, pos)
        }
        _ => Err(pos.err(format!("unknown input argument \"{key}\""))),
    }
}

fn input_positional_arg(c: &mut Cursor<'_>, args: &mut InputArgs) -> Result<(), CompileError> {
    let pos = c.here();
    match args.positionals {
        0 => once(&mut args.dev, name_or_id(c, "input device")?, "dev", pos)?,
        1 => once(&mut args.inst, c.expect_int_in("inst", 0, i64::from(MAX_INSTANCE_NUMBER))?, "inst", pos)?,
        _ => return Err(pos.err("too many positional input arguments")),
    }
    args.positionals += 1;
    Ok(())
}

fn input_one_arg(c: &mut Cursor<'_>, args: &mut InputArgs) -> Result<(), CompileError> {
    let named_key = match (c.peek().map(|t| &t.kind), c.peek_second().map(|t| &t.kind)) {
        (Some(TokenKind::Ident(key)), Some(TokenKind::Assign)) => Some(key.clone()),
        _ => None,
    };
    if let Some(key) = named_key {
        let pos = c.here();
        c.advance();
        c.advance();
        input_named_arg(c, &key, pos, args)
    } else {
        input_positional_arg(c, args)
    }
}

fn input_args(c: &mut Cursor<'_>) -> Result<(InputArgs, Pos), CompileError> {
    c.expect(&TokenKind::LParen, "`(` after input")?;
    let mut args = InputArgs::default();
    loop {
        input_one_arg(c, &mut args)?;
        if !c.accept(&TokenKind::Comma) {
            break;
        }
    }
    let close = c.expect(&TokenKind::RParen, "`)`")?;
    Ok((args, close))
}

fn resolve_input_device(
    c: &Cursor<'_>,
    dev: NameOrId,
    explicit: Option<(u8, Pos)>,
) -> Result<InputDeviceRef, CompileError> {
    let adapter = explicit.map(|(a, _)| a);
    match dev {
        NameOrId::Name(name, pos) => {
            let devices = c.resolver.resolve_input_device(&name);
            pick_named(&devices, |d| d.adapter_id, adapter, ("input device", &name), pos)
        }
        NameOrId::Id(id, pos) => {
            if !(0..=i64::from(MAX_SHORT_ADDRESS)).contains(&id) {
                return Err(pos.err(format!("device short address {id} out of range 0..={MAX_SHORT_ADDRESS}")));
            }
            Ok(InputDeviceRef {
                adapter_id: scope_or_primary(c, adapter),
                device_short_address: id as u8,
            })
        }
    }
}

fn input_group(c: &Cursor<'_>, (group, pos): (i64, Pos), args: &InputArgs) -> Result<InputSelector, CompileError> {
    if args.dev.is_some() || args.inst.is_some() {
        return Err(pos.err("group addressing excludes dev/inst"));
    }
    Ok(InputSelector::Group(InputGroupSelector {
        adapter_id: scope_or_primary(c, args.adapter.map(|(a, _)| a)),
        instance_group: group as u8,
        instance_type: args.instance_type.map(|(kind, _)| kind),
    }))
}

pub fn input_selector(c: &mut Cursor<'_>) -> Result<InputSelector, CompileError> {
    let (args, close) = input_args(c)?;
    if let Some(group) = args.group {
        return input_group(c, group, &args);
    }
    if let Some((_, pos)) = args.instance_type {
        return Err(pos.err("type=… narrows group addressing only: write input(group=G, type=T)"));
    }
    let Some(dev) = args.dev else {
        return Err(close.err("expected dev=… or group=…"));
    };
    let Some((inst, _)) = args.inst else {
        return Err(close.err("expected inst=…"));
    };
    let device = resolve_input_device(c, dev, args.adapter)?;
    Ok(InputSelector::Instance(InputRef {
        adapter_id: device.adapter_id,
        device_short_address: device.device_short_address,
        instance_number: inst as u8,
    }))
}

pub fn input_ref(c: &mut Cursor<'_>) -> Result<InputRef, CompileError> {
    let pos = c.here();
    match input_selector(c)? {
        InputSelector::Instance(input) => Ok(input),
        InputSelector::Group(_) => Err(pos.err(
            "instance-group addressing is only for `input(…) is <event>` triggers — use dev=…, inst=…",
        )),
    }
}

pub fn input_device_ref(c: &mut Cursor<'_>) -> Result<InputDeviceRef, CompileError> {
    c.expect(&TokenKind::LParen, "`(` after device")?;
    let named = c.accept_kw("dev");
    if named {
        c.expect(&TokenKind::Assign, "`=` after dev")?;
    }
    let dev = name_or_id(c, "input device")?;
    let explicit = adapter_clause(c)?.map(|a| (a, c.here()));
    c.expect(&TokenKind::RParen, "`)`")?;
    resolve_input_device(c, dev, explicit)
}

pub fn light_target(c: &mut Cursor<'_>) -> Result<LightTarget, CompileError> {
    if c.accept_kw("lamp") {
        return Ok(LightTarget::Lamp(lamp_ref(c)?));
    }
    if c.accept_kw("group") {
        return Ok(LightTarget::Group(group_ref(c)?));
    }
    if c.accept_kw("broadcast") {
        return Ok(LightTarget::Broadcast {
            adapter_id: c.resolver.primary_adapter(),
        });
    }
    if c.peek_kw("cluster") {
        return Err(c.err_here(
            "a cluster target is not taken here: HCL and a local scene act on this node's \
             lamp(…), group(…) or broadcast; a cluster scene is cluster.scene(n).recall(…)",
        ));
    }
    Err(c.err_here("expected lamp(…), group(…) or broadcast"))
}
