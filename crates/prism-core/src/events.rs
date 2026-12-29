//! Pointer, drag and keyboard events (see [`Div::on_hover`](crate::Div::on_hover),
//! [`Div::on_pointer_move`](crate::Div::on_pointer_move),
//! [`Div::on_drag`](crate::Div::on_drag) and
//! [`Div::on_key_down`](crate::Div::on_key_down)).
//!
//! Positions are in points, in the element's own coordinates: from its
//! top-left corner, whatever the layout direction.

/// A position in an element, in points from its top-left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct Point {
    /// Distance from the element's left edge.
    pub x: f32,
    /// Distance from the element's top edge.
    pub y: f32,
}

impl Point {
    /// The point (`x`, `y`).
    pub fn new(x: f32, y: f32) -> Self {
        Point { x, y }
    }
}

/// What happened to the pointer over an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub enum PointerPhase {
    /// It came over the element.
    Enter,
    /// It moved over the element.
    Move,
    /// It left the element.
    Leave,
}

impl PointerPhase {
    /// `enter`, `move` or `leave` (the name backends report).
    pub fn name(self) -> &'static str {
        match self {
            PointerPhase::Enter => "enter",
            PointerPhase::Move => "move",
            PointerPhase::Leave => "leave",
        }
    }

    /// Parses [`name`](Self::name)'s output.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "enter" => Some(PointerPhase::Enter),
            "move" => Some(PointerPhase::Move),
            "leave" => Some(PointerPhase::Leave),
            _ => None,
        }
    }
}

/// The pointer (mouse, trackpad, pen, a finger while it touches) over an
/// element: [`Div::on_pointer_move`](crate::Div::on_pointer_move).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct PointerEvent {
    /// Entered, moved or left.
    pub phase: PointerPhase,
    /// Where the pointer is, in the element.
    pub position: Point,
}

/// An element's frame (#192): its origin and size in points, in the
/// window's layout coordinates before any scrolling. Two frames inside the
/// same [`scroll()`](crate::scroll()) keep their distance as it scrolls, so
/// hit-testing rows against a point measured in the same space works at any
/// scroll offset; subtract the scroll view's offset (`on_scroll`) for the
/// position on screen. Transforms (`offset`, animations) are not included.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl Rect {
    /// The rectangle at (`x`, `y`) of `width` × `height`.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// Whether `p` is inside (edges included on the top and left).
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.x + self.width && p.y < self.y + self.height
    }

    /// Whether the two overlap (a rubber-band selection against a row).
    pub fn intersects(&self, other: &Rect) -> bool {
        self.x < other.x + other.width
            && other.x < self.x + self.width
            && self.y < other.y + other.height
            && other.y < self.y + self.height
    }

    /// Its center.
    pub fn center(&self) -> Point {
        Point::new(self.x + self.width / 2., self.y + self.height / 2.)
    }

    /// `p`, in this element's coordinates (`DragEvent::position`), as a
    /// point of the same space as the frames.
    pub fn to_layout(&self, p: Point) -> Point {
        Point::new(self.x + p.x, self.y + p.y)
    }
}

/// How far files dropped on a target are on their way to the app (#199):
/// [`Div::on_drop_progress`](crate::Div::on_drop_progress). Web only: the
/// browser sends them over the app's connection; natively they are on the
/// device already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropProgress {
    /// Bytes received so far, every dropped file included.
    pub sent: u64,
    /// Bytes of every dropped file.
    pub total: u64,
}

impl DropProgress {
    /// `sent / total`, from 0 to 1 (1 for empty files).
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            1.
        } else {
            (self.sent.min(self.total) as f64 / self.total as f64) as f32
        }
    }
}

/// An element was laid out: [`Div::on_layout`](crate::Div::on_layout)
/// (#192). Sent after the layout that placed it, when its frame changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutEvent {
    /// Where it is (see [`Rect`]).
    pub frame: Rect,
}

/// The pointer came over an element or left it:
/// [`Div::on_hover`](crate::Div::on_hover).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoverEvent {
    /// `true` when it came over the element, `false` when it left.
    pub hovered: bool,
}

/// Files dropped on a drop target:
/// [`Div::on_drop_files`](crate::Div::on_drop_files) (#111).
#[derive(Clone, Debug, PartialEq)]
pub struct FileDropEvent {
    /// The dropped files the target accepts, readable like picked ones
    /// ([`PickedFile::read`](crate::PickedFile::read)): on the web the
    /// browser uploaded them over the app's connection first.
    pub files: Vec<crate::PickedFile>,
}

/// Why files dropped on a drop target did not reach the app (#290).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub enum DropError {
    /// None of the files is of a type the target takes.
    NotAccepted,
    /// More files or bytes than the app takes at once (web: the web app's
    /// `upload_limits`), or more drops uploading at the same time than it
    /// allows.
    Limits,
    /// The server receives too many files from every session right now:
    /// try again later (web).
    Busy,
    /// The files could not be read or stored: the app's data directory is
    /// not writable, a file vanished, the upload was cut off.
    Failed,
}

impl DropError {
    /// Short name (`not_accepted`, `limits`, `busy`, `failed`), as remote
    /// hosts report it.
    pub fn name(self) -> &'static str {
        match self {
            DropError::NotAccepted => "not_accepted",
            DropError::Limits => "limits",
            DropError::Busy => "busy",
            DropError::Failed => "failed",
        }
    }

    /// The error named `name` (see [`name`](Self::name)).
    pub fn from_name(name: &str) -> Option<DropError> {
        [
            DropError::NotAccepted,
            DropError::Limits,
            DropError::Busy,
            DropError::Failed,
        ]
        .into_iter()
        .find(|e| e.name() == name)
    }

    /// The details of `failed` dropped files out of `dropped` that could
    /// not be copied where the app reads them (native backends).
    pub fn unread(failed: usize, dropped: usize) -> String {
        format!("{failed} of {dropped} dropped files could not be read")
    }
}

/// Files dropped on a drop target were refused, or failed to arrive
/// (#290): [`Div::on_drop_error`](crate::Div::on_drop_error).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropErrorEvent {
    /// What went wrong, to word the app's own message.
    pub error: DropError,
    /// The details, in English (for a log).
    pub reason: String,
}

/// Where a drag is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub enum DragPhase {
    /// The pointer went down on the element and moved past the platform's
    /// slop: the drag starts.
    Start,
    /// The pointer moved.
    Move,
    /// The pointer was released.
    End,
    /// The platform took the gesture over (a scroll, a system gesture, the
    /// window lost focus): undo what the drag previewed.
    Cancel,
}

impl DragPhase {
    /// `start`, `move`, `end` or `cancel` (the name backends report).
    pub fn name(self) -> &'static str {
        match self {
            DragPhase::Start => "start",
            DragPhase::Move => "move",
            DragPhase::End => "end",
            DragPhase::Cancel => "cancel",
        }
    }

    /// Parses [`name`](Self::name)'s output.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "start" => Some(DragPhase::Start),
            "move" => Some(DragPhase::Move),
            "end" => Some(DragPhase::End),
            "cancel" => Some(DragPhase::Cancel),
            _ => None,
        }
    }
}

/// A drag on an element: [`Div::on_drag`](crate::Div::on_drag).
///
/// `start` is where the pointer went down, in the element's coordinates at
/// that moment; `translation` is how far it moved since. Moving the
/// element while it is dragged (drag to reorder) does not change them.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct DragEvent {
    /// Started, moved, ended or cancelled.
    pub phase: DragPhase,
    /// Where the pointer went down, in the element.
    pub start: Point,
    /// How far the pointer moved since it went down, in points.
    pub translation: Point,
    /// The mouse button held (#136): [`PointerButton::Primary`] for a
    /// finger, a pen or the main button.
    pub button: PointerButton,
    /// Keys held now (Shift to constrain, Option to duplicate…): updated on
    /// every move (#223), and a `Move` where the drag is comes when only the
    /// keys change (the web and macOS), so ⇧ and ⌥ act live.
    pub modifiers: Modifiers,
}

/// A mouse button (#136): which one drags ([`DragEvent::button`]) and which
/// ones may start a drag ([`Div::drag_buttons`](crate::Div::drag_buttons)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub enum PointerButton {
    /// The main button (left, or right for left-handed setups), a finger,
    /// a pen.
    #[default]
    Primary,
    /// The middle button (pressing the wheel): panning a canvas.
    Middle,
    /// The secondary button (right).
    Secondary,
    /// Another button, numbered as the platform does (back, forward…).
    Other(u8),
}

impl PointerButton {
    /// The back button (thumb button of a mouse), as the web numbers it.
    pub const BACK: PointerButton = PointerButton::Other(3);
    /// The forward button, as the web numbers it.
    pub const FORWARD: PointerButton = PointerButton::Other(4);

    /// `primary`, `middle`, `secondary` or `other:N` (as backends report it).
    pub fn name(self) -> String {
        match self {
            PointerButton::Primary => "primary".into(),
            PointerButton::Middle => "middle".into(),
            PointerButton::Secondary => "secondary".into(),
            PointerButton::Other(n) => format!("other:{n}"),
        }
    }

    /// Parses [`name`](Self::name)'s output.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "primary" => PointerButton::Primary,
            "middle" => PointerButton::Middle,
            "secondary" => PointerButton::Secondary,
            other => PointerButton::Other(other.strip_prefix("other:")?.parse().ok()?),
        })
    }

    /// The [`pointer_mask`] bit that lets this button start a drag (none
    /// for other buttons).
    pub fn drag_bit(self) -> u8 {
        match self {
            PointerButton::Primary => pointer_mask::DRAG,
            PointerButton::Middle => pointer_mask::DRAG_MIDDLE,
            PointerButton::Secondary => pointer_mask::DRAG_SECONDARY,
            PointerButton::Other(_) => 0,
        }
    }
}

impl DragEvent {
    /// Where the pointer is now, in the element's coordinates at the start
    /// of the drag (`start + translation`).
    pub fn position(&self) -> Point {
        Point::new(
            self.start.x + self.translation.x,
            self.start.y + self.translation.y,
        )
    }
}

/// What an element carries when it is dragged (#251):
/// [`Div::draggable`](crate::Div::draggable). Its `kind` says which drop
/// targets take it ([`Div::on_drop_payload`](crate::Div::on_drop_payload),
/// [`Div::on_drag_over`](crate::Div::on_drag_over)); `data` is the app's
/// own (an id, JSON). It stays in the app: nothing goes through the
/// system's pasteboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragPayload {
    /// What it is (`"card"`, `"component"`): targets accept kinds.
    pub kind: String,
    /// The app's data (an id, JSON).
    pub data: String,
    /// What follows the pointer during the drag.
    pub preview: DragPreview,
}

impl DragPayload {
    /// A payload of `kind` carrying `data`, previewed by a snapshot of the
    /// element.
    pub fn new(kind: impl Into<String>, data: impl Into<String>) -> Self {
        DragPayload {
            kind: kind.into(),
            data: data.into(),
            preview: DragPreview::Snapshot,
        }
    }

    /// Sets what follows the pointer ([`DragPreview::None`] when the app
    /// moves the element itself, with `on_drag`).
    pub fn preview(mut self, preview: DragPreview) -> Self {
        self.preview = preview;
        self
    }
}

/// What follows the pointer while a [`DragPayload`] is dragged (#251).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub enum DragPreview {
    /// A see-through picture of the dragged element, held where it was
    /// grabbed.
    #[default]
    Snapshot,
    /// Nothing (the app shows the drag itself).
    None,
}

/// Where a dragged payload is over a drop target:
/// [`DragOverEvent::phase`] (#251).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DragOverPhase {
    /// The payload came over the target.
    Enter,
    /// It moved over the target (or the keys held changed, or a scroll view
    /// scrolled under it).
    Move,
    /// It left the target: the pointer went elsewhere, it was dropped
    /// (after [`on_drop_payload`](crate::Div::on_drop_payload)), or the drag
    /// was cancelled. Clear insertion marks here.
    Leave,
}

/// A dragged payload over a drop target:
/// [`Div::on_drag_over`](crate::Div::on_drag_over) (#251).
#[derive(Clone, Debug, PartialEq)]
pub struct DragOverEvent {
    /// Entered, moved or left.
    pub phase: DragOverPhase,
    /// What is dragged.
    pub payload: DragPayload,
    /// Where the pointer is, in the target (in its content for a scroll
    /// view: scrolling included). The last position for `Leave`.
    pub position: Point,
    /// Keys held now.
    pub modifiers: Modifiers,
}

/// A payload dropped on a target:
/// [`Div::on_drop_payload`](crate::Div::on_drop_payload) (#251).
#[derive(Clone, Debug, PartialEq)]
pub struct DropEvent {
    /// What was dropped.
    pub payload: DragPayload,
    /// Where it was released, in the target (in its content for a scroll
    /// view: scrolling included).
    pub position: Point,
    /// Keys held at the release (⌥ to copy instead of moving).
    pub modifiers: Modifiers,
}

/// The drop target a backend found under a dragged payload (#251):
/// `UiEvent::PayloadDrag`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct DropPoint {
    /// The target, the innermost node under the pointer that accepts the
    /// payload's kind (not the dragged element or what is inside it).
    pub target: crate::NodeId,
    /// The pointer in the target (its content for a scroll view).
    pub position: Point,
}

/// Modifier keys held during a key press.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct Modifiers {
    /// Shift.
    pub shift: bool,
    /// Control.
    pub control: bool,
    /// Option / Alt.
    pub alt: bool,
    /// Command (⌘) on Apple platforms, the Windows / Super key elsewhere.
    pub meta: bool,
}

impl Modifiers {
    /// No key held.
    pub const NONE: Modifiers = Modifiers {
        shift: false,
        control: false,
        alt: false,
        meta: false,
    };

    /// Bit mask as backends report it: 1 shift, 2 control, 4 alt, 8 meta.
    pub fn bits(self) -> u8 {
        self.shift as u8
            | (self.control as u8) << 1
            | (self.alt as u8) << 2
            | (self.meta as u8) << 3
    }

    /// Parses [`bits`](Self::bits).
    pub fn from_bits(bits: u8) -> Self {
        Modifiers {
            shift: bits & 1 != 0,
            control: bits & 2 != 0,
            alt: bits & 4 != 0,
            meta: bits & 8 != 0,
        }
    }

    /// The platform's shortcut modifier is held: Command on Apple
    /// platforms, Control elsewhere.
    pub fn command(self) -> bool {
        if cfg!(target_vendor = "apple") {
            self.meta
        } else {
            self.control
        }
    }

    /// No modifier is held.
    pub fn is_empty(self) -> bool {
        self.bits() == 0
    }
}

/// A key was pressed: [`Div::on_key_down`](crate::Div::on_key_down) and
/// [`on_global_key_down`](crate::Div::on_global_key_down).
///
/// `key` uses the web's `KeyboardEvent.key` names on every platform: a
/// printed character (`"a"`, `"A"`, `"7"`, `" "`), or one of
/// `"Escape"`, `"Enter"`, `"Tab"`, `"Backspace"`, `"Delete"`,
/// `"ArrowUp"`, `"ArrowDown"`, `"ArrowLeft"`, `"ArrowRight"`, `"Home"`,
/// `"End"`, `"PageUp"`, `"PageDown"`, `"F1"`…`"F12"`, `"MediaPlayPause"`,
/// `"ContextMenu"`. A TV remote reports its arrows and `"Enter"` (select),
/// `"MediaPlayPause"`, and `"Escape"` for Menu / Back when the app listens
/// for it; an Android D-pad its arrows and `"Enter"`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct KeyEvent {
    /// The key's name (see above).
    pub key: String,
    /// Modifiers held.
    pub modifiers: Modifiers,
    /// Sent again because the key is held down.
    pub repeat: bool,
    /// While a text input or area has the focus: its selection or caret
    /// when the key was pressed, before the key acts (#86), in characters
    /// like [`on_select`](crate::TextInput::on_select). So Enter can split
    /// a block at the caret, Backspace at `0..0` merge it with the previous
    /// one, ↑ on the first line move to the previous block. `None` when no
    /// field has the focus (or the platform cannot tell: watchOS).
    pub selection: Option<crate::SelectionEvent>,
    /// While a text field has the focus: where its caret was when the key
    /// was pressed, before the key acts (#211), wrapped lines included. So
    /// ↑ can leave a multi-line field only from its first visual line.
    /// `None` when no field has the focus (or the platform cannot tell:
    /// watchOS). See [`at`](Self::at).
    pub edges: Option<CaretEdges>,
}

/// Where a text field's caret is (#211): at the start or end of its text,
/// on its first or last visual line (wrapping included). All `false` while
/// text is selected: the key then acts on the selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct CaretEdges {
    /// Before the first character.
    pub start: bool,
    /// After the last character.
    pub end: bool,
    /// On the first visual line (a single-line field: always).
    pub first_line: bool,
    /// On the last visual line (a single-line field: always).
    pub last_line: bool,
}

/// An edge of a text field's caret ([`Div::consume_key_at`](crate::Div::consume_key_at), #211).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CaretEdge {
    /// Before the first character: ← or Backspace leave the field.
    Start,
    /// After the last character: → or Delete leave the field.
    End,
    /// On the first visual line: ↑ leaves the field.
    FirstLine,
    /// On the last visual line: ↓ leaves the field.
    LastLine,
}

impl CaretEdge {
    /// The name backends receive (`ArrowUp@first-line`).
    pub fn name(self) -> &'static str {
        match self {
            CaretEdge::Start => "start",
            CaretEdge::End => "end",
            CaretEdge::FirstLine => "first-line",
            CaretEdge::LastLine => "last-line",
        }
    }

    /// Parses [`name`](Self::name).
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "start" => CaretEdge::Start,
            "end" => CaretEdge::End,
            "first-line" => CaretEdge::FirstLine,
            "last-line" => CaretEdge::LastLine,
            _ => return None,
        })
    }
}

impl CaretEdges {
    /// The caret of a field with nothing selected: at `caret` of `len`
    /// characters, on `line` of `lines` visual lines (from 0).
    pub fn caret(caret: usize, len: usize, line: usize, lines: usize) -> Self {
        CaretEdges {
            start: caret == 0,
            end: caret >= len,
            first_line: line == 0,
            last_line: line + 1 >= lines,
        }
    }

    /// Whether the caret is at `edge`.
    pub fn at(self, edge: CaretEdge) -> bool {
        match edge {
            CaretEdge::Start => self.start,
            CaretEdge::End => self.end,
            CaretEdge::FirstLine => self.first_line,
            CaretEdge::LastLine => self.last_line,
        }
    }

    /// As backends send it: the letters `s`, `e`, `f`, `l` of the edges
    /// the caret is at (`"sfl"`: the start of a single-line field).
    pub fn encode(self) -> String {
        [
            (self.start, 's'),
            (self.end, 'e'),
            (self.first_line, 'f'),
            (self.last_line, 'l'),
        ]
        .into_iter()
        .filter_map(|(on, c)| on.then_some(c))
        .collect()
    }

    /// Parses [`encode`](Self::encode).
    pub fn decode(s: &str) -> Self {
        CaretEdges {
            start: s.contains('s'),
            end: s.contains('e'),
            first_line: s.contains('f'),
            last_line: s.contains('l'),
        }
    }
}

/// Whether a `consume_keys` entry (`"ArrowUp"`, or `"ArrowUp@first-line"`
/// from [`Div::consume_key_at`](crate::Div::consume_key_at)) takes `key`
/// pressed with the caret at `edges` (#211). With no text field focused
/// (`None`), an entry with an edge takes it too: there is no caret to move.
///
/// An entry with modifiers (`"cmd+b"`, #294) never matches here, where
/// the modifiers held are unknown: see [`consume_entry_matches_event`].
pub fn consume_entry_matches(entry: &str, key: &str, edges: Option<CaretEdges>) -> bool {
    let (mods, entry) = consume_entry_modifiers(entry);
    mods.is_none() && consume_entry_key_matches(entry, key, edges)
}

/// Whether a `consume_keys` entry takes the press `key` (#181, #211,
/// #294): its key and edge as [`consume_entry_matches`] says, and an
/// entry with modifiers (`"cmd+b"`, `"cmd+shift+z"`) only with exactly
/// those modifiers held, `cmd` being ⌘ on Apple platforms and Ctrl
/// elsewhere (as [`Modifiers::command`] says). An entry without
/// modifiers takes the key whatever is held, as before.
pub fn consume_entry_matches_event(entry: &str, key: &KeyEvent) -> bool {
    let (mods, rest) = consume_entry_modifiers(entry);
    if let Some(want) = mods {
        let held = key.modifiers;
        let command = held.command();
        // The platform's other control key (⌃ on Apple, the Windows key
        // elsewhere) is its own.
        let other = if cfg!(target_vendor = "apple") {
            held.control
        } else {
            held.meta
        };
        if want.command != command
            || want.ctrl != other
            || want.alt != held.alt
            || want.shift != held.shift
        {
            return false;
        }
        // A letter with modifiers, whatever its case (⇧ makes it upper).
        if rest.chars().count() == 1 && rest.eq_ignore_ascii_case(&key.key) {
            return true;
        }
    }
    consume_entry_key_matches(rest, &key.key, key.edges)
}

/// The modifiers of a `consume_keys` entry (`cmd+`, `ctrl+`, `alt+`,
/// `shift+` before its key), and the rest.
fn consume_entry_modifiers(entry: &str) -> (Option<EntryModifiers>, &str) {
    let mut mods = EntryModifiers::default();
    let mut rest = entry;
    let mut any = false;
    while let Some((prefix, after)) = rest.split_once('+') {
        // `"+"` and `"cmd++"`: the key itself is a plus.
        if after.is_empty() {
            break;
        }
        match prefix {
            "cmd" => mods.command = true,
            "ctrl" => mods.ctrl = true,
            "alt" => mods.alt = true,
            "shift" => mods.shift = true,
            _ => break,
        }
        any = true;
        rest = after;
    }
    (any.then_some(mods), rest)
}

/// The modifiers a `consume_keys` entry names.
#[derive(Clone, Copy, Default)]
struct EntryModifiers {
    command: bool,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

fn consume_entry_key_matches(entry: &str, key: &str, edges: Option<CaretEdges>) -> bool {
    match entry.split_once('@') {
        None => entry == key,
        Some((k, edge)) => {
            k == key && CaretEdge::from_name(edge).is_some_and(|e| edges.is_none_or(|c| c.at(e)))
        }
    }
}

impl KeyEvent {
    /// A press of `key` without modifiers.
    pub fn new(key: impl Into<String>) -> Self {
        KeyEvent {
            key: key.into(),
            modifiers: Modifiers::default(),
            repeat: false,
            selection: None,
            edges: None,
        }
    }

    /// The same press, made while a text field had `selection`.
    pub fn with_selection(mut self, selection: impl Into<crate::SelectionEvent>) -> Self {
        self.selection = Some(selection.into());
        self
    }

    /// The same press, made with a text field's caret at `edges`.
    pub fn with_edges(mut self, edges: CaretEdges) -> Self {
        self.edges = Some(edges);
        self
    }

    /// Whether a text field's caret was at `edge` when the key was pressed
    /// (#211), `true` when no field has the focus: the same rule as
    /// [`consume_key_at`](crate::Div::consume_key_at), so a handler moves the
    /// focus exactly when the key was taken from the field.
    ///
    /// ```ignore
    /// if e.is("ArrowUp") && e.at(CaretEdge::FirstLine) { this.focus_previous(cx) }
    /// ```
    pub fn at(&self, edge: CaretEdge) -> bool {
        self.edges.is_none_or(|c| c.at(edge))
    }

    /// Whether this is `key` (`e.is("Escape")`). Single letters compare
    /// without case.
    pub fn is(&self, key: &str) -> bool {
        self.key == key || (key.chars().count() == 1 && self.key.eq_ignore_ascii_case(key))
    }

    /// Whether the key prints a character (as opposed to Escape, arrows…).
    pub fn is_character(&self) -> bool {
        self.key.chars().count() == 1
    }
}

/// Which pointer events a node reports ([`Patch::SetPointerEvents`](crate::Patch::SetPointerEvents)).
pub mod pointer_mask {
    /// Enter and leave.
    pub const HOVER: u8 = 1;
    /// Moves over the node.
    pub const MOVE: u8 = 2;
    /// Drags starting on the node.
    pub const DRAG: u8 = 4;
    /// Mouse wheel and trackpad scrolling over the node (#133).
    pub const WHEEL: u8 = 8;
    /// Pinches over the node (#133).
    pub const MAGNIFY: u8 = 16;
    /// Drags with the middle button (#136). `DRAG` is the primary button's.
    pub const DRAG_MIDDLE: u8 = 32;
    /// Drags with the secondary button (#136).
    pub const DRAG_SECONDARY: u8 = 64;
    /// Every drag bit.
    pub const DRAG_ANY: u8 = DRAG | DRAG_MIDDLE | DRAG_SECONDARY;
    /// Clicks with the middle, back and forward buttons (#215).
    pub const AUX_CLICK: u8 = 128;
}

/// Where a trackpad gesture is: [`WheelEvent::phase`],
/// [`MagnifyEvent::phase`] (#133).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub enum GesturePhase {
    /// No gesture: a mouse wheel's notch, or a platform that does not say
    /// (the web).
    #[default]
    None,
    /// The fingers started the gesture.
    Start,
    /// The fingers moved.
    Move,
    /// The fingers left (scrolling may go on with [`Momentum`](Self::Momentum)),
    /// or the momentum stopped.
    End,
    /// Scrolling goes on by inertia after the fingers left (trackpads).
    Momentum,
}

impl GesturePhase {
    /// `none`, `start`, `move`, `end` or `momentum` (as backends report it).
    pub fn name(self) -> &'static str {
        match self {
            GesturePhase::None => "none",
            GesturePhase::Start => "start",
            GesturePhase::Move => "move",
            GesturePhase::End => "end",
            GesturePhase::Momentum => "momentum",
        }
    }

    /// Parses [`name`](Self::name)'s output.
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::None,
            Self::Start,
            Self::Move,
            Self::End,
            Self::Momentum,
        ]
        .into_iter()
        .find(|p| p.name() == name)
    }
}

/// The mouse wheel turned or two fingers scrolled on a trackpad over an
/// element: [`Div::on_wheel`](crate::Div::on_wheel) (#133).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct WheelEvent {
    /// How far to scroll, in points, like the web's `deltaX` / `deltaY`:
    /// positive `y` scrolls down (toward the end), positive `x` toward the
    /// trailing edge, after the user's « natural scrolling » setting. To
    /// pan a canvas, move its content by `-delta`.
    pub delta: Point,
    /// Where the pointer is, in the element.
    pub position: Point,
    /// Keys held (⌘ / Ctrl + wheel commonly zooms, Shift scrolls sideways).
    pub modifiers: Modifiers,
    /// The trackpad gesture's phase; [`GesturePhase::None`] for a wheel.
    pub phase: GesturePhase,
    /// Point-precise deltas (a trackpad, a smooth wheel) rather than coarse
    /// wheel steps.
    pub precise: bool,
}

/// Two fingers pinched over an element: [`Div::on_magnify`](crate::Div::on_magnify)
/// (#133). Browsers report a trackpad pinch as Ctrl + wheel: it arrives here.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "ota", derive(serde::Serialize, serde::Deserialize))]
pub struct MagnifyEvent {
    /// How much to scale by since the previous event: above 1 zooms in.
    /// Multiply the zoom by it, around [`position`](Self::position).
    pub scale: f32,
    /// Where the pointer (or the pinch's center) is, in the element.
    pub position: Point,
    /// The gesture's phase ([`GesturePhase::None`] where unknown).
    pub phase: GesturePhase,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_bits_round_trip() {
        for p in [PointerPhase::Enter, PointerPhase::Move, PointerPhase::Leave] {
            assert_eq!(PointerPhase::from_name(p.name()), Some(p));
        }
        for p in [
            DragPhase::Start,
            DragPhase::Move,
            DragPhase::End,
            DragPhase::Cancel,
        ] {
            assert_eq!(DragPhase::from_name(p.name()), Some(p));
        }
        let m = Modifiers {
            shift: true,
            meta: true,
            ..Default::default()
        };
        assert_eq!(m.bits(), 9);
        assert_eq!(Modifiers::from_bits(9), m);
        assert!(Modifiers::default().is_empty());
        let k = KeyEvent::new("A");
        assert!(k.is("a") && k.is("A") && k.is_character());
        assert!(!KeyEvent::new("Escape").is_character());
        let d = DragEvent {
            phase: DragPhase::Move,
            start: Point::new(10., 5.),
            translation: Point::new(-4., 20.),
            button: PointerButton::Middle,
            modifiers: Modifiers::default(),
        };
        for b in [
            PointerButton::Primary,
            PointerButton::Middle,
            PointerButton::Secondary,
            PointerButton::Other(4),
        ] {
            assert_eq!(PointerButton::from_name(&b.name()), Some(b));
        }
        assert_eq!(PointerButton::from_name("other:x"), None);
        assert_eq!(d.position(), Point::new(6., 25.));
    }
}
