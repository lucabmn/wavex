//! A skill head and its history change as a single register. File data lives in R2.
use super::*;

impl RegistryDoc {
    pub fn skill_entries(&self) -> Vec<(String, Value)> {
        self.overlay_rows("skills")
            .into_iter()
            .filter_map(|mut row| Some((row.id, row.fields.remove("entry")?)))
            .collect()
    }

    pub fn put_skill(&mut self, id: &str, entry: Value) -> Result<(), DocError> {
        self.write(
            "skills",
            id,
            OpKind::Upsert,
            BTreeMap::from([("entry".into(), entry)]),
        )
    }
}
