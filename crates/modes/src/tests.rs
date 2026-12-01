use super::*;
use study_core::Block;

fn items(n: usize) -> Vec<StudyItem> {
    (0..n)
        .map(|i| StudyItem {
            card_id: format!("c{i}"),
            prompt: vec![Block::text(format!("term {i}"))],
            answer: vec![Block::text(format!("definition {i}"))],
            answer_text: format!("definition {i}"),
        })
        .collect()
}

fn item_of(prompt: &Side, items: &[StudyItem]) -> usize {
    items.iter().position(|i| &i.prompt == prompt).unwrap()
}

fn start_mode(mode: Mode, n: usize) -> (Vec<StudyItem>, Box<dyn StudySession>) {
    let it = items(n);
    let s = start(
        mode,
        it.clone(),
        AnswerRules::default(),
        SessionOptions::default(),
        7,
    )
    .unwrap();
    (it, s)
}

#[test]
fn empty_sets_are_refused() {
    assert_eq!(
        start(
            Mode::Learn,
            vec![],
            AnswerRules::default(),
            SessionOptions::default(),
            1
        )
        .err(),
        Some(SessionError::NoItems)
    );
}

#[test]
fn flashcards_repeat_still_learning_cards() {
    let (_, mut s) = start_mode(Mode::Flashcards, 3);
    let mut answers = 0;
    let mut missed_once = false;
    while let Some(p) = s.next() {
        let Prompt::Flashcard { round, .. } = p else {
            panic!()
        };
        let known = missed_once || round > 1;
        missed_once = true;
        s.answer(Answer::Known(known)).unwrap();
        answers += 1;
        assert!(answers < 10);
    }
    assert!(s.finished());
    assert_eq!(
        answers, 4,
        "one card was marked still learning and came back"
    );
    assert_eq!(s.progress().done, 3);
    assert!(matches!(
        s.answer(Answer::Known(true)),
        Err(SessionError::Finished)
    ));
}

#[test]
fn learn_needs_choice_then_writing() {
    let (it, mut s) = start_mode(Mode::Learn, 10);
    let mut steps = 0;
    let mut written = 0;
    while let Some(p) = s.next() {
        steps += 1;
        assert!(steps < 100);
        match p {
            Prompt::MultipleChoice { prompt, options } => {
                assert!(options.len() == OPTIONS);
                let i = item_of(&prompt, &it);
                let right = options.iter().position(|o| o == &it[i].answer).unwrap();
                // Options are all different.
                for (a, o) in options.iter().enumerate() {
                    for b in &options[a + 1..] {
                        assert_ne!(o, b);
                    }
                }
                let f = s.answer(Answer::Choice(right)).unwrap();
                assert!(f.correct);
                assert_eq!(f.expected_choice, Some(right));
            }
            Prompt::Written { prompt } => {
                written += 1;
                let i = item_of(&prompt, &it);
                let f = s
                    .answer(Answer::Text(it[i].answer_text.to_uppercase()))
                    .unwrap();
                assert!(f.correct);
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(written, 10);
    assert_eq!(steps, 20, "every card: one choice, one written");
    assert_eq!(s.progress().done, 10);
}

#[test]
fn learn_wrong_answers_come_back_and_can_be_overridden() {
    let (it, mut s) = start_mode(Mode::Learn, 3);
    // First card: answer wrong.
    let Some(Prompt::MultipleChoice { prompt, options }) = s.next() else {
        panic!()
    };
    let i = item_of(&prompt, &it);
    let wrong = options.iter().position(|o| o != &it[i].answer).unwrap();
    let f = s.answer(Answer::Choice(wrong)).unwrap();
    assert!(!f.correct);
    assert_eq!(f.expected, it[i].answer);
    let mut seen_again = false;
    let mut overridden = false;
    let mut steps = 0;
    while let Some(p) = s.next() {
        steps += 1;
        assert!(steps < 50);
        match p {
            Prompt::MultipleChoice { prompt, options } => {
                let j = item_of(&prompt, &it);
                seen_again |= j == i;
                let right = options.iter().position(|o| o == &it[j].answer).unwrap();
                s.answer(Answer::Choice(right)).unwrap();
            }
            Prompt::Written { prompt } => {
                let j = item_of(&prompt, &it);
                if !overridden {
                    let f = s.answer(Answer::Text("a synonym".into())).unwrap();
                    assert!(!f.correct);
                    let f = s.answer(Answer::Override).unwrap();
                    assert!(f.correct);
                    overridden = true;
                } else {
                    s.answer(Answer::Text(it[j].answer_text.clone())).unwrap();
                }
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(seen_again);
    assert!(overridden);
    assert!(s.finished());
    assert_eq!(s.progress().wrong, 1);
}

#[test]
fn write_mode_repeats_misses_and_accepts_typos() {
    let (it, mut s) = start_mode(Mode::Write, 3);
    let mut first = true;
    let mut answers = 0;
    while let Some(Prompt::Written { prompt }) = s.next() {
        answers += 1;
        let i = item_of(&prompt, &it);
        if first {
            first = false;
            let f = s.answer(Answer::Text("".into())).unwrap();
            assert!(!f.correct);
            continue;
        }
        // "defintion 2": one letter missing.
        let typo = it[i].answer_text.replacen("ni", "n", 1);
        let f = s.answer(Answer::Text(typo)).unwrap();
        assert!(f.correct);
        assert_eq!(f.verdict, Verdict::AlmostCorrect);
    }
    assert_eq!(answers, 4);
    assert!(s.finished());
}

#[test]
fn write_mode_asks_picture_answers_as_choices() {
    let mut it = items(4);
    it[0].answer = vec![Block::Image {
        media: "a".repeat(64),
        alt: None,
        crop: None,
    }];
    it[0].answer_text = String::new();
    let mut s = start(
        Mode::Write,
        it.clone(),
        AnswerRules::default(),
        SessionOptions {
            shuffle: false,
            ..Default::default()
        },
        3,
    )
    .unwrap();
    let Some(Prompt::MultipleChoice { options, .. }) = s.next() else {
        panic!()
    };
    // Stable across calls.
    let Some(Prompt::MultipleChoice { options: again, .. }) = s.next() else {
        panic!()
    };
    assert_eq!(options, again);
    let right = options.iter().position(|o| o == &it[0].answer).unwrap();
    assert!(s.answer(Answer::Choice(right)).unwrap().correct);
}

#[test]
fn match_pairs_up() {
    let (it, mut s) = start_mode(Mode::Match, 8);
    let Some(Prompt::Match { tiles }) = s.next() else {
        panic!()
    };
    assert_eq!(tiles.len(), 12);
    // A wrong pair: two prompts.
    let prompts: Vec<&MatchTile> = tiles
        .iter()
        .filter(|t| it.iter().any(|i| i.prompt == t.side))
        .collect();
    assert!(
        !s.answer(Answer::Pair(prompts[0].id, prompts[1].id))
            .unwrap()
            .correct
    );
    for p in prompts {
        let i = item_of(&p.side, &it);
        let a = tiles.iter().find(|t| t.side == it[i].answer).unwrap();
        assert!(s.answer(Answer::Pair(p.id, a.id)).unwrap().correct);
    }
    assert!(s.finished());
    assert_eq!(s.progress().wrong, 1);
    assert!(s.next().is_none());
}

#[test]
fn test_mode_scores_at_the_end() {
    let it = items(9);
    let opts = SessionOptions {
        test_questions: 9,
        ..Default::default()
    };
    let mut s = start(Mode::Test, it.clone(), AnswerRules::default(), opts, 11).unwrap();
    let Some(Prompt::Test { questions }) = s.next() else {
        panic!()
    };
    assert_eq!(questions.len(), 9);
    let mut kinds = [0; 3];
    // Answer everything right except the last question, which is skipped.
    let mut answers = Vec::new();
    for q in &questions {
        answers.push(match q {
            Question::TrueFalse { prompt, statement } => {
                kinds[0] += 1;
                let i = item_of(prompt, &it);
                Some(TestAnswer::TrueFalse(&it[i].answer == statement))
            }
            Question::MultipleChoice { prompt, options } => {
                kinds[1] += 1;
                let i = item_of(prompt, &it);
                Some(TestAnswer::Choice(
                    options.iter().position(|o| o == &it[i].answer).unwrap(),
                ))
            }
            Question::Written { prompt } => {
                kinds[2] += 1;
                let i = item_of(prompt, &it);
                Some(TestAnswer::Text(it[i].answer_text.clone()))
            }
        });
    }
    assert_eq!(kinds, [3, 3, 3]);
    answers[8] = None;
    let f = s.answer(Answer::Test(answers)).unwrap();
    assert_eq!(f.score, Some(89));
    assert_eq!(f.results.iter().filter(|r| r.correct).count(), 8);
    assert_eq!(f.log.len(), 9);
    assert!(s.finished());
}

#[test]
fn reverse_swaps_sides() {
    let it = items(2);
    let opts = SessionOptions {
        reverse: true,
        shuffle: false,
        ..Default::default()
    };
    let mut s = start(Mode::Write, it.clone(), AnswerRules::default(), opts, 1).unwrap();
    let Some(Prompt::Written { prompt }) = s.next() else {
        panic!()
    };
    assert_eq!(prompt, it[0].answer);
    assert!(s.answer(Answer::Text("term 0".into())).unwrap().correct);
}

#[test]
fn single_card_test_still_works() {
    let it = items(1);
    let mut s = start(
        Mode::Test,
        it,
        AnswerRules::default(),
        SessionOptions::default(),
        5,
    )
    .unwrap();
    let Some(Prompt::Test { questions }) = s.next() else {
        panic!()
    };
    assert_eq!(questions.len(), 1);
}

#[test]
fn prompts_serialize_for_the_ui() {
    let (_, mut s) = start_mode(Mode::Flashcards, 1);
    let json = serde_json::to_value(s.next().unwrap()).unwrap();
    assert_eq!(json["kind"], "flashcard");
    let a: Answer = serde_json::from_str(r#"{"kind":"pair","value":[1,2]}"#).unwrap();
    assert_eq!(a, Answer::Pair(1, 2));
    let a: Answer = serde_json::from_str(
        r#"{"kind":"test","value":[{"kind":"true_false","value":true},null]}"#,
    )
    .unwrap();
    assert_eq!(
        a,
        Answer::Test(vec![Some(TestAnswer::TrueFalse(true)), None])
    );
}
