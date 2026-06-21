use std::{cell::RefCell, rc::Rc};

use crate::{
    compute_fixpoint,
    rustc_interface::{
        data_structures::fx::FxHashSet,
        middle::{
            mir::{self, BasicBlock, Local},
            ty,
        },
        mir_dataflow::{ResultsCursor, impls::MaybeLiveLocals},
    },
};

/// wrapper around rustc's own liveness analysis (`MaybeLiveLocals`),
/// used as ground truth for the `liveness` yield check.
///
/// for a resume block, the live-on-entry set is
/// the locals that must survive the suspension
#[derive(Clone)]
pub struct RustcLiveness<'a, 'tcx> {
    cursor: Rc<RefCell<ResultsCursor<'a, 'tcx, MaybeLiveLocals>>>,
}

impl<'a, 'tcx> RustcLiveness<'a, 'tcx> {
    /// run liveness analysis over `body` once
    pub fn new(tcx: ty::TyCtxt<'tcx>, body: &'a mir::Body<'tcx>) -> Self {
        Self {
            cursor: Rc::new(RefCell::new(
                compute_fixpoint(MaybeLiveLocals, tcx, body).into_results_cursor(body),
            )),
        }
    }

    /// returns the locals live on entry to (resume) `block`
    pub fn live_on_entry(&self, block: BasicBlock) -> FxHashSet<Local> {
        let mut cursor = self.cursor.borrow_mut();
        cursor.seek_to_block_start(block);
        cursor.get().iter().collect()
    }
}
