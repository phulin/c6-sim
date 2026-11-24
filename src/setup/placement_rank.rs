pub(in crate::setup) struct Ranked<T> {
    pub(in crate::setup) value: T,
    pub(in crate::setup) score: u32,
}

// The stock partition changes the order of tied scores.
pub(in crate::setup) fn rank<T>(entries: &mut [Ranked<T>]) {
    let Some(last) = entries.len().checked_sub(1) else {
        return;
    };
    if last == 0 {
        return;
    }
    if entries[last].score > entries[0].score {
        entries.swap(0, last);
    }
    if last == 1 {
        return;
    }
    let mid = last / 2;
    if entries[0].score <= entries[mid].score {
        entries.swap(0, mid);
    } else if entries[mid].score <= entries[last].score {
        entries.swap(mid, last);
    }
    if last == 2 {
        return;
    }
    let pivot = entries[mid].score;
    let (mut left, mut right) = (1, last - 1);
    loop {
        while entries[left].score > pivot {
            left += 1;
        }
        while entries[right].score < pivot {
            right -= 1;
        }
        if left > right {
            break;
        }
        if left < right {
            entries.swap(left, right);
        }
        left += 1;
        right -= 1;
        if left > right {
            break;
        }
    }
    rank(&mut entries[..=right]);
    rank(&mut entries[left..]);
}
