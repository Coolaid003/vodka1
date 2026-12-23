//! Choice order, preview and commit. A pending choice uses the same indices
//! as the file, independent of the display order and the currently visible rows.

use super::*;
use crate::settings::{Pick, QUEUED, draw_scale_value, ours, save_choices, scaled_default};
use larp_game::settings::{Setting, Target, When};
use larp_overlay::settings::Control;

const PAUSE: Duration = Duration::from_millis(400);

pub(super) fn default_value(s: &State, opt: &Opt) -> Option<f64> {
    let def = opt.def;
    match def.target {
        Target::Upscaler => Some(f64::from(larp_gpu::dlss::default_upscaler())),
        Target::UpscalerScale => Some(f64::from(larp_gpu::dlss::default_scale(crate::console::current()))),
        Target::FrameGenerator => {
            Some(s.menu.frame_gen.auto.unwrap_or(larp_gpu::dlssfg::Backend::Dlss).setting())
        }
        Target::RainFix => {
            let on = crate::settings::rain_fix_default(std::env::var("LARP_RAIN_FIX").ok().as_deref());
            Some(if on { 1.0 } else { 0.0 })
        }
        _ => crate::settings::layer_default(def)
            .and_then(|text| def.choices.iter().find(|c| c.text == text))
            .map(|c| c.value)
            .or_else(|| Some(scaled_default(def.key, opt.title?, draw_scale_value(&s.opts)))),
    }
}

fn hidden(def: &Setting, index: usize) -> bool {
    def.target == Target::UpscalerScale && def.choices[index].value == 1.0 && !larp_gpu::dlss::native_available()
}

/// Whether the saved choice changes anything at the next start. The default
/// and the choice it stands for are the same.
pub(super) fn waits_for_start(s: &State, opt: &Opt, saved: Pick) -> bool {
    let value = |pick: Pick| pick.map(|i| opt.def.choices[i].value).or_else(|| default_value(s, opt));
    matches!(opt.when(s.live), When::Start(_)) && saved != opt.running && value(saved) != value(opt.running)
}

pub(super) fn effective(s: &State, opt: &Opt) -> Option<f64> {
    if let Some((_, value)) = opt.env {
        return Some(value);
    }
    let def = opt.def;
    let pick = s.menu.shown_index(Item::Option(def.key)).or(opt.wanted);
    match pick {
        // A saved Native may have come from a different profile.
        Some(i) if hidden(def, i) => Some(2.0 / 3.0),
        Some(i) => Some(def.choices[i].value),
        None => default_value(s, opt),
    }
}

// In Simple the tone row edits both underlying settings. There is no
// third INI key, so merely switching levels cannot change the image.
pub(super) fn linked_lut(s: &State, key: &str) -> bool {
    key == "hdr_lut_tone"
        && option(s, "hdr_controls").and_then(|o| effective(s, o)) == Some(0.)
}

pub(super) fn mixed_lut(s: &State, key: &str) -> bool {
    linked_lut(s, key)
        && s.menu.shown_index(Item::Option("hdr_lut_tone")).is_none()
        && option(s, "hdr_lut_tone").and_then(|o| effective(s, o))
            != option(s, "hdr_lut_color").and_then(|o| effective(s, o))
}

fn apply_lut(tone: f64, color: f64) {
    if larp_gpu::tonemap::loaded_for_session() {
        larp_gpu::tonemap::ask_lut(tone, color);
    }
}

fn save_lut(s: &mut State, to: Pick) {
    let Some(tone) = s.opts.iter().position(|o| o.def.key == "hdr_lut_tone") else { return };
    let Some(color) = s.opts.iter().position(|o| o.def.key == "hdr_lut_color") else { return };
    let a = s.opts[tone].def;
    let b = s.opts[color].def;
    debug_assert_eq!(a.choices, b.choices);
    let text = to.map_or("default", |i| a.choices[i].text);
    if let Err(e) = save_choices(&s.path, &mut s.file, &[(a, text), (b, text)]) {
        // Revert both channels, including a split value predating Simple.
        apply_lut(s.opts[tone].written().unwrap_or(100.), s.opts[color].written().unwrap_or(100.));
        s.menu.report(Err("Could not save settings.ini. Check file access and try again.".into()), "");
        tracing::warn!(path = %s.path.display(), %e, "settings: LUT blend not saved");
        return;
    }
    for i in [tone, color] {
        s.opts[i].wanted = to;
        s.opts[i].running = to;
    }
    let blend = to.map_or(100., |i| a.choices[i].value);
    apply_lut(blend, blend);
    s.menu.report(Ok(()), &format!("Game LUT: {blend}%"));
}

pub(super) struct Steps {
    pub order: std::borrow::Cow<'static, [usize]>,
    pub at: Option<usize>,
}

impl Steps {
    pub fn option(s: &State, opt: &Opt) -> Self {
        let def = opt.def;
        // The nit ranges are already sorted, with an optional leading Auto.
        // Avoid allocating and sorting up to 3602 indices on every slider move.
        if matches!(def.key, "hdr_peak_brightness" | "hdr_mapper_peak" | "hdr_scene_nits" | "hdr_paper_white") {
            static INDICES: std::sync::LazyLock<Vec<usize>> =
                std::sync::LazyLock::new(|| (0..3602).collect());
            let at = effective(s, opt).map(|v| {
                let index = def.choices.partition_point(|c| c.value < v);
                index.min(def.choices.len() - 1)
            });
            return Self { order: (&INDICES[..def.choices.len()]).into(), at };
        }
        let mut order = catalog::order(def);
        order.retain(|&i| !hidden(def, i));
        let mut current = effective(s, opt);
        if mixed_lut(s, def.key) {
            let color = option(s, "hdr_lut_color").and_then(|o| effective(s, o));
            current = current.zip(color).map(|(tone, color)| ((tone + color) * 0.5).round());
        }
        let at = current.and_then(|v| order.iter().enumerate()
            .min_by(|&(_, &a), &(_, &b)| {
                (def.choices[a].value - v).abs().total_cmp(&(def.choices[b].value - v).abs())
            }).map(|(i, _)| i));
        Self { order: order.into(), at }
    }

    fn next(&self, action: Action, switch: bool) -> Option<usize> {
        let last = self.order.len().checked_sub(1)?;
        let index = match action {
            Action::Fraction(f) => (f.clamp(0.0, 1.0) * last as f32).round() as usize,
            Action::Press if switch => usize::from(self.at == Some(0)),
            Action::Step(d) => self.at.map_or(0, |at| at.saturating_add_signed(d as isize).min(last)),
            _ => return None,
        };
        (self.at != Some(index)).then(|| self.order[index])
    }
}

fn previews(def: &Setting) -> bool {
    matches!(def.target, Target::FirstPersonFov | Target::PanelScale | Target::PanelKey | Target::ColorFilter
        | Target::NeuralRenderingScale | Target::HdrGrade { .. } | Target::HdrMap { .. })
}

pub(super) fn edit(s: &mut State, item: Item, action: Action, now: Instant) -> bool {
    if let Item::Control(id) = item {
        if controls::fixed(id).is_some() {
            return false;
        }
        if let Err(why) = controls::active() {
            s.menu.report(Err(why.into()), "");
            return true;
        }
    }
    let (steps, switch) = match item {
        Item::Option(key) => {
            let Some(opt) = option(s, key) else { return false };
            let kind = catalog::kind(opt.def);
            if opt.env.is_some() || kind == catalog::Kind::Fixed {
                return false;
            }
            // Until the title publishes its calibration, "Game" has no
            // numeric starting point. Don't let a wheel tick jump to zero.
            if matches!(key, "hdr_peak_brightness" | "hdr_brightness" | "hdr_black_level")
                && matches!(action, Action::Step(_)) && effective(s, opt).is_none()
            {
                return false;
            }
            let mut steps = Steps::option(s, opt);
            if matches!(action, Action::Fraction(_)) && mixed_lut(s, key) {
                // A click at the displayed midpoint still links unequal values.
                steps.at = None;
            }
            (steps, kind == catalog::Kind::Switch)
        }
        Item::Control(Id::ResetDefaults) => {
            if action != Action::Press {
                return false;
            }
            if s.menu.armed {
                s.menu.report(controls::reset(Id::ResetDefaults), "Mouse and keyboard reset.");
            }
            s.menu.armed = !s.menu.armed;
            return true;
        }
        Item::Control(Id::Bind(i)) if action == Action::Press => {
            s.menu.rebind = Some(Rebind { control_idx: i, wait_release: true, ..Default::default() });
            s.menu.repeat = None;
            s.menu.status = None;
            return true;
        }
        Item::Control(id) => {
            let at = s.menu.shown_index(item).unwrap_or_else(|| controls::index(id));
            let switch = matches!(controls::control(id, Some(at), false), Control::Switch(_));
            (Steps { order: (0..controls::count(id)).collect::<Vec<_>>().into(), at: Some(at) }, switch)
        }
    };
    if action == Action::Reset {
        s.menu.pending = None;
        commit(s, item, None);
        return true;
    }
    let Some(index) = steps.next(action, switch) else { return false };
    if let Item::Option(key) = item && let Some(o) = option(s, key)
        && previews(o.def)
    {
        let value = o.def.choices[index].value;
        if linked_lut(s, key) {
            apply_lut(value, value);
        } else {
            ours(o.def, Some(value));
        }
    }
    s.menu.pending = Some(Pending { item, index, due: now + PAUSE });
    s.menu.status = None;
    true
}

/// Saves the step still waiting, if any. False if that failed.
pub(super) fn flush(s: &mut State) -> bool {
    let Some(p) = s.menu.pending.take() else { return true };
    commit(s, p.item, Some(p.index));
    s.menu.status.as_ref().is_none_or(|s| !s.problem)
}

fn commit(s: &mut State, item: Item, index: Pick) {
    match item {
        Item::Control(id) => {
            let result = index.map_or_else(|| controls::reset(id), |i| controls::apply(id, i));
            s.menu.report(result, &format!("{} saved.", controls::words(id).0));
        }
        Item::Option(key) if linked_lut(s, key) => save_lut(s, index),
        Item::Option(key) => {
            let Some(o) = s.opts.iter().position(|o| o.def.key == key) else { return };
            change(s, o, index);
        }
    }
}

pub(super) fn first_person(s: &mut State) {
    if let Some(i) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson) {
        change(s, i, Some(usize::from(!crate::firstperson::on())));
    }
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start.
pub(super) fn change(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    if opt.env.is_some() || to.is_some_and(|i| hidden(opt.def, i)) {
        return;
    }
    s.menu.status = None;
    if opt.wanted == to {
        if previews(opt.def) {
            ours(opt.def, opt.written());
        }
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    let text = to.map_or("default", |i| def.choices[i].text);
    if let Err(e) = save_choices(&s.path, &mut s.file, &[(def, text)]) {
        // Roll back any live preview to the last saved choice.
        if previews(def) {
            ours(def, opt.written());
        }
        s.menu.report(Err("Could not save settings.ini. Check file access and try again.".into()), "");
        tracing::warn!(path = %s.path.display(), %e, "settings: menu choice not saved");
        return;
    }
    opt.wanted = to;
    let report = framegen::report(s, def.key);
    let later = waits_for_start(s, &s.opts[o], to);
    let opt = &mut s.opts[o];
    let label = catalog::words(def.key).label;
    let value = to.map_or_else(|| "Default".into(), |i| catalog::choice(def.key, def.choices[i].text));
    let suffix = match &report.tag {
        Some(tag) => format!(" ({tag})"),
        None if later => ", from the next start".into(),
        None => String::new(),
    };
    s.menu.report(Ok(()), &format!("{label}: {value}{suffix}"));
    let saved = format!("written to {}", s.path.display());
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            ours(def, to.map(|i| def.choices[i].value));
            if def.target == Target::Upscaler && s.live && crate::settings::queue_taa_for_switch(&mut s.opts) {
                QUEUED.store(true, std::sync::atomic::Ordering::Release);
            }
            if w == When::Now {
                "at once, by the layer"
            } else {
                "at the title's frame reset, which the layer asks for"
            }.to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        s.opts[o].text(to)
    );
}
