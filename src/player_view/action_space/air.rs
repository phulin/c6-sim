use super::{ActionSpace, PlayerView};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    if let Some(orders) = view.air_orders() {
        out.families.extend(orders.families());
    }
}
