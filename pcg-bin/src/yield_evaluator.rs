/// evaluates the handling of yield points in PCG impl
use pcg::{
    PcgOutput,
    pcg::{EvalStmtPhase, place_capabilities::PlaceCapabilities},
    rustc_interface::middle::{
        mir::{BasicBlock, Body, Operand, TerminatorKind},
    },
    utils::{
        CompilerCtxt, Place, display::DisplayWithCtxt, rustc_liveness::RustcLiveness,
        eval_utils::{moved_out_kept_exclusive, resume_gained_capability},
    },
};

struct YieldPoint<'tcx> {
    at: BasicBlock,
    resume_at: BasicBlock,
    resume_arg: Place<'tcx>,
    moved_out: Option<Place<'tcx>>,
}

/// find every `yield` in the body
fn find_yield_points<'tcx>(body: &Body<'tcx>) -> Vec<YieldPoint<'tcx>> {
    body.basic_blocks
        .iter_enumerated()
        .filter_map(|(bb, data)| match &data.terminator().kind {
            TerminatorKind::Yield {
                value,
                resume,
                resume_arg,
                ..
            } => Some(YieldPoint {
                at: bb,
                resume_at: *resume,
                resume_arg: (*resume_arg).into(),
                moved_out: match value {
                    Operand::Move(place) => Some((*place).into()),
                    _ => None,
                },
            }),
            _ => None,
        })
        .collect()
}

/// run all yield checks over every `yield` in `body`
pub fn run<'a, 'tcx>(body: &Body<'tcx>, output: &mut PcgOutput<'a, 'tcx>, fn_name: &str) {
    let yield_points = find_yield_points(body);
    if yield_points.is_empty() {
        return;
    }

    let ctxt = output.ctxt();
    let rustc_liveness = RustcLiveness::new(ctxt.tcx(), body);
    let mut problems: Vec<String> = Vec::new();

    for point in &yield_points {
        let Ok(Some(yield_block)) = output.get_all_for_bb(point.at) else {
            continue;
        };
        let Ok(Some(resume_block)) = output.get_all_for_bb(point.resume_at) else {
            continue;
        };

        let (Some(last), Some(first)) = (
            yield_block.statements.last(),
            resume_block.statements.first(),
        ) else {
            continue;
        };
        let yield_caps = last.states[EvalStmtPhase::PreOperands].capabilities();
        let resume_caps = first.states[EvalStmtPhase::PreOperands].capabilities();

        problems.extend(check_no_gain(
            point,
            yield_caps,
            resume_caps,
            &rustc_liveness,
            body.arg_count,
            ctxt,
        ));
        problems.extend(check_moved_out(point, resume_caps, ctxt));
        problems.extend(check_liveness(
            point,
            yield_caps,
            resume_caps,
            &rustc_liveness,
            body.arg_count,
            ctxt,
        ));
    }

    report(fn_name, &problems);
}

fn check_no_gain<'a, 'tcx>(
    point: &YieldPoint<'tcx>,
    yield_caps: &PlaceCapabilities<'tcx>,
    resume_caps: &PlaceCapabilities<'tcx>,
    rustc_liveness: &RustcLiveness<'_, 'tcx>,
    arg_count: usize,
    ctxt: CompilerCtxt<'a, 'tcx>,
) -> Vec<String> {
    use pcg::pcg::CapabilityKind;
    let live_at_resume = rustc_liveness.live_on_entry(point.resume_at);
    let mut problems = Vec::new();

    for (place, resume_cap) in resume_caps.capabilities_iter() {
        if place == point.resume_arg || Some(place) == point.moved_out {
            continue;
        }
        let yield_cap = yield_caps.capability_of(place);
        let gained = match yield_cap {
            Some(yc) => resume_gained_capability(yc, Some(resume_cap)),
            None => true,
        };
        if !gained {
            continue;
        }
        // allow the W→E restoration for live-at-resume locals
        let rust_local = place.to_rust_place(ctxt).local;
        let is_arg = rust_local.as_usize() >= 1 && rust_local.as_usize() <= arg_count;
        if yield_cap == Some(CapabilityKind::Write)
            && resume_cap == CapabilityKind::Exclusive
            && place.projection.is_empty()
            && (is_arg || live_at_resume.contains(&rust_local))
        {
            continue;
        }
        problems.push(format!(
            "  NO-GAIN: {} is {yield_cap:?} at {:?} (yield) but {resume_cap:?} at {:?} (resume),\
             resume gained capability",
            place.display_string(ctxt),
            point.at,
            point.resume_at,
        ));
    }
    problems
}

fn check_moved_out<'a, 'tcx>(
    point: &YieldPoint<'tcx>,
    resume_caps: &PlaceCapabilities<'tcx>,
    ctxt: CompilerCtxt<'a, 'tcx>,
) -> Vec<String> {
    let mut problems = Vec::new();
    if let Some(moved) = point.moved_out {
        let resume_cap = resume_caps.capability_of(moved);
        if moved_out_kept_exclusive(resume_cap) {
            problems.push(format!(
                "  MOVED-RETAINED: {} was moved out at {:?} (yield)\
                 but has E at {:?} (resume), should be W or absent",
                moved.display_string(ctxt),
                point.at,
                point.resume_at,
            ));
        }
    }
    problems
}

fn check_liveness<'a, 'tcx>(
    point: &YieldPoint<'tcx>,
    yield_caps: &PlaceCapabilities<'tcx>,
    resume_caps: &PlaceCapabilities<'tcx>,
    rustc_liveness: &RustcLiveness<'_, 'tcx>,
    arg_count: usize,
    ctxt: CompilerCtxt<'a, 'tcx>,
) -> Vec<String> {
    let mut problems = Vec::new();
    let live_at_resume = rustc_liveness.live_on_entry(point.resume_at);
    let resume_arg_local = point.resume_arg.to_rust_place(ctxt).local;

    for local in live_at_resume {
        // skip coroutine args (`_1..=arg_count`): re-supplied each resume, not saved
        if local.as_usize() >= 1 && local.as_usize() <= arg_count {
            continue;
        }
        if local == resume_arg_local {
            continue;
        }

        let places_for_local: Vec<_> = resume_caps
            .capabilities_iter()
            .filter(|(place, _)| place.to_rust_place(ctxt).local == local)
            .collect();

        if places_for_local.is_empty() {
            continue;
        }

        let has_meaningful_cap = places_for_local
            .iter()
            .any(|(_, cap)| matches!(cap, pcg::pcg::CapabilityKind::Exclusive | pcg::pcg::CapabilityKind::Read));

        if !has_meaningful_cap {
            let yield_caps_for_local: Vec<_> = yield_caps
                .capabilities_iter()
                .filter(|(place, _)| place.to_rust_place(ctxt).local == local)
                .map(|(p, c)| format!("{}:{c:?}", p.display_string(ctxt)))
                .collect();
            let yield_summary = if yield_caps_for_local.is_empty() {
                "not tracked at yield".to_string()
            } else {
                yield_caps_for_local.join(", ")
            };
            problems.push(format!(
                "  LIVENESS: {local:?} is live at {:?} (resume) per rustc, \
                but PCG gives it only W, at yield {:?}: [{yield_summary}]",
                point.resume_at,
                point.at,
            ));
        }
    }
    problems
}

fn report(fn_name: &str, problems: &[String]) {
    if problems.is_empty() {
        eprintln!("// PCG YIELD CHECK: {fn_name} OK");
    } else {
        eprintln!("// PCG YIELD CHECK VIOLATIONS in {fn_name}:");
        for problem in problems {
            eprintln!("{problem}");
        }
    }
}
