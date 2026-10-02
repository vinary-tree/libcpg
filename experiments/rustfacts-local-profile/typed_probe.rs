#![feature(rustc_private)]

extern crate rustc_driver;
extern crate rustc_interface;
extern crate rustc_middle;

use rustc_driver::{Callbacks, Compilation, run_compiler};
use rustc_interface::interface::Compiler;
use rustc_middle::ty::TyCtxt;

struct QueryContextProbe;

impl Callbacks for QueryContextProbe {
    fn after_expansion<'tcx>(&mut self, _compiler: &Compiler, tcx: TyCtxt<'tcx>) -> Compilation {
        let mut bodies = 0usize;
        for def_id in tcx.hir_body_owners() {
            let body = tcx.mir_built(def_id).borrow();
            eprintln!("BODY\t{}\t{:?}", tcx.def_path_str(def_id.to_def_id()), body.phase);
            bodies += 1;
        }
        eprintln!("BODY_COUNT\t{bodies}");
        Compilation::Continue
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    run_compiler(&args, &mut QueryContextProbe);
}
