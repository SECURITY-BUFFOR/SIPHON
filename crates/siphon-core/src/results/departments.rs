//! What the departments of a client did.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::progress::{Step, Went};

/// Fewer people than this can be recognised by the numbers of their department.
const FEW: usize = 5;

#[derive(Clone, Default, Serialize)]
pub(crate) struct Department {
    pub name: Option<String>,
    pub people: usize,
    /// Those whose email was sent.
    pub sent: usize,
    pub clicked: usize,
    pub password: usize,
    pub real: usize,
    pub reported: usize,
}

/// "Sales", "sales " and "SALES" are the same.
pub(crate) fn key(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

/// By name, and at the end those without one.
pub(crate) fn departments(all: &[Went]) -> Vec<Department> {
    let mut found: BTreeMap<String, (HashMap<String, usize>, Department)> = BTreeMap::new();
    for w in all {
        let name = w.department();
        let (names, d) = found.entry(key(&name)).or_default();
        *names.entry(name).or_default() += 1;
        d.people += 1;
        d.sent += usize::from(w.did(Step::Sent));
        d.clicked += usize::from(w.did(Step::Clicked));
        d.password += usize::from(w.did(Step::Password));
        d.real += usize::from(w.did(Step::Real));
        d.reported += usize::from(w.row.reported.is_some());
    }
    let nobody = found.remove("").map(|(_, d)| d);
    let named = found.into_values().map(|(names, d)| {
        // As most of them have it.
        let often = |a: &(String, usize), b: &(String, usize)| a.1.cmp(&b.1).then(b.0.cmp(&a.0));
        let name = names.into_iter().max_by(often).map(|(n, _)| n);
        Department { name, ..d }
    });
    named.chain(nobody).collect()
}

/// Which departments have to be put together in a file without names. `sizes` says for each of
/// them how many people it has, in each campaign. As many larger ones go with the small ones as
/// it takes that nobody can work out the numbers of a small one from the total.
pub(crate) fn too_small(sizes: &[Vec<usize>]) -> Vec<usize> {
    let is_few = |people: usize| (1..FEW).contains(&people);
    let has_few = |row: &Vec<usize>| row.iter().any(|people| is_few(*people));
    let mut inside: Vec<bool> = sizes.iter().map(has_few).collect();
    let campaigns = 0..sizes.first().map_or(0, Vec::len);
    loop {
        let together = |c: &usize| -> usize {
            let rows = sizes.iter().zip(&inside).filter(|(_, inside)| **inside);
            rows.map(|(row, _)| row[*c]).sum()
        };
        let next = campaigns.clone().filter(|c| is_few(together(c)));
        let next = next.filter_map(|c| {
            let others = (0..sizes.len()).filter(|n| !inside[*n] && sizes[*n][c] > 0);
            others.min_by_key(|n| sizes[*n][c])
        });
        match next.min() {
            Some(n) => inside[n] = true,
            None => break,
        }
    }
    (0..sizes.len()).filter(|n| inside[*n]).collect()
}

/// What is said of `count` departments in place of their names.
pub(crate) fn put_together(count: usize, all: usize) -> String {
    if count == all {
        return "All, put together".into();
    }
    format!("{count} others, put together")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_works_out_a_small_department() {
        let one = |sizes: &[usize]| {
            let sizes: Vec<Vec<usize>> = sizes.iter().map(|n| vec![*n]).collect();
            too_small(&sizes)
        };
        assert!(one(&[]).is_empty());
        assert!(one(&[5, 9]).is_empty());
        assert_eq!(one(&[4, 9, 1]), [0, 2]);
        // Everybody else is in the total, so one more goes with the only small one.
        assert_eq!(one(&[20, 3, 6]), [1, 2]);
        assert_eq!(one(&[6, 3]), [0, 1]);
        assert_eq!(one(&[1]), [0]);
    }

    #[test]
    fn a_department_is_small_when_it_is_in_one_campaign() {
        assert!(too_small(&[vec![9, 0], vec![7, 8]]).is_empty());
        assert_eq!(too_small(&[vec![9, 4], vec![7, 8], vec![30, 30]]), [0, 1]);
        // In the second campaign the two small ones are still too few.
        let all = [vec![4, 1], vec![3, 2], vec![8, 6], vec![9, 0]];
        assert_eq!(too_small(&all), [0, 1, 2]);
    }
}
