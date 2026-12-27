use slint::{Model, ModelRc, VecModel};

/// Makes `model` hold `rows`, touching only what differs. Replacing a model
/// would close the menu open on one of its rows, and with the design read live
/// so does setting the same one again. So `set` gets one only when `model` is
/// not one of ours yet.
pub fn update<T: Clone + PartialEq + 'static>(model: &ModelRc<T>, rows: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    let Some(current) = model.as_any().downcast_ref::<VecModel<T>>() else {
        return set(ModelRc::new(VecModel::from(rows)));
    };
    let keep = rows.len();
    for (index, row) in rows.into_iter().enumerate() {
        match current.row_data(index) {
            Some(old) if old == row => {}
            Some(_) => current.set_row_data(index, row),
            None => current.push(row),
        }
    }
    while current.row_count() > keep {
        current.remove(current.row_count() - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_model_and_follows_the_rows() {
        let mut model = ModelRc::default();
        update(&model.clone(), vec![1, 2, 3], |new| model = new);
        assert_eq!(model.row_count(), 3);
        for rows in [vec![1, 5], vec![1, 5, 6], vec![]] {
            update(&model, rows.clone(), |_| panic!("not the same model"));
            assert_eq!(model.iter().collect::<Vec<_>>(), rows);
        }
    }
}
