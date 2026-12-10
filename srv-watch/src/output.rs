/// Rows as aligned columns, with the last one left unpadded so it's easy to cut out.
pub fn table(rows: &[Vec<String>]) -> String {
    let width = |column: usize| rows.iter().filter_map(|row| row.get(column)).map(|cell| cell.chars().count()).max().unwrap_or(0);
    rows.iter()
        .map(|row| {
            let cells = row.iter().enumerate().map(|(column, cell)| {
                if column + 1 == row.len() { cell.clone() } else { format!("{cell:<0$}", width(column)) }
            });
            format!("{}\n", cells.collect::<Vec<_>>().join("  "))
        })
        .collect()
}

pub fn megabytes(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / 1_048_576.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_every_column_but_the_last() {
        let rows = [vec!["0".to_string(), "Cats".into(), "https://a".into()], vec!["1".into(), "Long name".into(), "https://b".into()]];
        assert_eq!(table(&rows), "0  Cats       https://a\n1  Long name  https://b\n");
        assert_eq!(table(&[]), "");
    }
}
