from unittest import TestCase

from reading_list_multiturn import page_source


class PageSourceTests(TestCase):
    def test_extracts_html_when_the_answer_also_contains_a_json_block(self):
        html = '<!DOCTYPE html>\n<html lang="en"></html>'
        answer = f'```json\n{{"status":"done"}}\n```\n\n```html\n{html}\n```'
        self.assertEqual(page_source(answer), html)

    def test_leaves_multiple_html_candidates_for_the_reviewer(self):
        answer = '```html\n<html>First</html>\n```\n\n```html\n<html>Second</html>\n```'
        self.assertEqual(page_source(answer), answer)
