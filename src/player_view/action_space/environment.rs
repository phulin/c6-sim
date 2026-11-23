use super::{ActionSpace, PlayerView};

pub(super) fn add(view: &PlayerView<'_>, out: &mut ActionSpace) {
    out.families.extend(view.dedication_options());
    out.families.extend(view.unit_reward_options());
}
