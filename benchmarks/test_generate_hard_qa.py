import unittest

from generate_hard_qa import agrees, valid_candidate

PASSAGE = "甲城人口約12萬人，乙城人口約8萬人。兩城之間有一條長45公里的鐵路。"


class HardQaTests(unittest.TestCase):
    def test_candidate_must_quote_the_passage_and_hide_the_answer(self):
        self.assertTrue(valid_candidate(PASSAGE, "哪座城市人口較多？", "甲城", set()))
        self.assertFalse(valid_candidate(PASSAGE, "哪座城市人口較多？", "丙城", set()))
        self.assertFalse(valid_candidate(PASSAGE, "甲城人口較多嗎？答案是甲城", "甲城", set()))
        self.assertFalse(valid_candidate(PASSAGE, "哪座城市人口較多？", "", set()))
        self.assertFalse(valid_candidate(PASSAGE, "哪座城市人口較多？", "甲城", {"哪座城市人口較多"}))

    def test_candidate_rejects_long_answers(self):
        self.assertFalse(valid_candidate(PASSAGE, "鐵路在哪？", PASSAGE, set()))

    def test_solver_must_match_the_answer_exactly_after_normalization(self):
        self.assertTrue(agrees("45公里", " 「45公里」。"))
        self.assertFalse(agrees("45公里", "長45公里"))
        self.assertFalse(agrees("45公里", "資料不足"))


if __name__ == "__main__":
    unittest.main()
