use slint::{Model, ModelRc, VecModel};

/// Makes `model` hold `rows`, touching only what differs. Replacing a model
/// would close the menu open on one of its rows. Returns a new model when
/// `model` is not one of ours yet.
pub fn update<T: Clone + PartialEq + 'static>(model: ModelRc<T>, rows: Vec<T>) -> ModelRc<T> {
    let Some(current) = model.as_any().downcast_ref::<VecModel<T>>() else {
        return ModelRc::new(VecModel::from(rows));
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
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_model_and_follows_the_rows() {
        let first = update(ModelRc::default(), vec![1, 2, 3]);
        let second = update(first.clone(), vec![1, 5]);
        assert!(first == second, "the same model");
        assert_eq!(second.iter().collect::<Vec<_>>(), [1, 5]);
        assert_eq!(update(second, vec![1, 5, 6]).iter().collect::<Vec<_>>(), [1, 5, 6]);
    }
}
