use ceh_core::booking::{booking_lines, normalize_booking_details, parse_offers};
use serde_json::Value;
#[test]
fn rust_public_booking_data_matches_python_goldens() {
    let corpus: Value = serde_json::from_str(include_str!(
        "../../../../contracts/fixtures/booking-offers.json"
    ))
    .unwrap();
    for case in corpus["cases"].as_array().unwrap() {
        let actual = match case["operation"].as_str().unwrap() {
            "parse" => serde_json::to_value(parse_offers(&case["input"])).unwrap(),
            "normalize" => serde_json::to_value(normalize_booking_details(&case["input"])).unwrap(),
            "lines" => serde_json::to_value(booking_lines(&case["input"])).unwrap(),
            _ => panic!("Unknown fixture operation"),
        };
        assert_eq!(actual, case["expected"], "fixture {}", case["id"]);
    }
}

#[test]
fn a_free_time_is_picked_past_the_first_ones_and_near_the_middle() {
    use ceh_core::booking::choose_free_slot;
    assert_eq!(choose_free_slot(0, 0.5), None);
    assert_eq!(choose_free_slot(1, 0.9), Some(0));
    for unit in [0.0, 0.3, 0.99] {
        assert_eq!(choose_free_slot(2, unit), Some(1));
    }
    let picks = |count| (0..1000).map(|step| choose_free_slot(count, f64::from(step) / 1000.0).unwrap()).collect::<Vec<_>>();
    assert!(picks(4).iter().all(|index| (1..4).contains(index)));
    let seven = picks(7);
    assert!(seven.iter().all(|index| (2..7).contains(index)));
    // The middle of the five remaining (index 4) is picked more often than either end.
    let share = |index| seven.iter().filter(|pick| **pick == index).count();
    assert!(share(4) > share(2) && share(4) > share(6));
    assert_eq!(choose_free_slot(7, 1.5), Some(6));
}
