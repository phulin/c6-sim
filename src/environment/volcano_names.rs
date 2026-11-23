//! Ordered civilization reservations for the stock volcano name ordinals.

pub(super) const COUNT: u8 = 118;

pub(super) fn reservations(civilization: &str) -> &'static [u8] {
    match civilization {
        "america" => &[33, 43, 52, 70, 86, 92, 116],
        "arabia" => &[36],
        "brazil" => &[78],
        "canada" => &[108],
        "china" => &[74],
        "england" => &[100],
        "france" => &[75, 83],
        "germany" => &[46],
        "greece" => &[56, 69, 107],
        "inca" => &[16, 35, 37, 85, 95, 112],
        "india" => &[10],
        "japan" => &[6, 27, 93, 111],
        "kongo" => &[15],
        "maori" => &[62, 64, 68, 79, 88, 89, 104, 105, 114],
        "norway" => &[12, 32],
        "ottoman" => &[0, 57, 58, 66],
        "rome" => &[25, 47, 77, 101, 113],
        "russia" => &[8, 13, 22, 44, 98],
        "spain" => &[106],
        "sweden" => &[2, 26, 29, 49, 87],
        _ => &[],
    }
}
