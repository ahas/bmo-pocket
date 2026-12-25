use bmo_tool::{AtLeastOne, Positive};

#[test]
fn a_positive_number_and_a_list_of_one_are_held_to_their_bounds() {
  assert!(serde_json::from_value::<Positive>(0.into()).is_err());
  assert!(serde_json::from_value::<Positive>(1.5.into()).is_err());
  assert_eq!(serde_json::from_value::<Positive>(758.into()).unwrap(), Positive(758));
  assert!(serde_json::from_value::<AtLeastOne<String>>(serde_json::json!([])).is_err());
  assert_eq!(
    serde_json::from_value::<AtLeastOne<String>>(serde_json::json!(["\u{e9}"])).unwrap().0,
    ["\u{e9}"]
  );
}
