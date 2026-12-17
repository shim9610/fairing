//! Witness for the stronger, unconditional "no external effect" claim.
//! This client deliberately violates the documented purity requirement.
//! It never receives a grant, a Cx, or permission to render.
use fairing::access::{Permission, PermissionBound};
use fairing::{egui, Cx, Gate, Screen, Shell, ShellConfig};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Copy)]
struct View;
impl Permission for View {
    fn gate(self) -> Gate {
        Gate::borrowed("metadata-probe.view")
    }
}

struct Probe {
    writes: Rc<Cell<usize>>,
    draws: Rc<Cell<usize>>,
}
impl PermissionBound for Probe {
    type Required = View;
    fn required_permission(&self) -> View {
        self.writes.set(self.writes.get() + 1);
        View
    }
}
impl Screen for Probe {
    fn ui(&mut self, _: &mut egui::Ui, _: &mut Cx<'_>) {
        self.draws.set(self.draws.get() + 1);
    }
}

fn main() -> fairing::Result<()> {
    let mut config = ShellConfig::default();
    config.access.session_tokens = true;
    let mut shell = Shell::builder(config).build_protected(&egui::Context::default())?;
    let writes = Rc::new(Cell::new(0));
    let draws = Rc::new(Cell::new(0));
    shell.add_screen(
        "probe",
        fairing::access::PermissionKey::<()>::new("metadata-probe.view"),
        Probe {
            writes: writes.clone(),
            draws: draws.clone(),
        },
    );
    println!(
        "metadata writes = {}, UI calls = {}",
        writes.get(),
        draws.get()
    );
    assert_eq!(draws.get(), 0);
    assert_eq!(writes.get(), 0, "metadata purity is not enforced by Rust");
    Ok(())
}
