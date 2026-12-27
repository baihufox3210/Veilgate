"""Browser checks for the scripted revisions of the Quiet Shelf benchmark."""

EXTRA_ROUNDS = (
    ("Filter the reading list by status", """Extend the previous Quiet Shelf document.
Keep all three books, their order, reading notes, and responsive grid unchanged.
Add a native select with an accessible label "Status filter". Put exactly these options
in order: All (value all), Reading (reading), Up next (up-next), and Finished (finished).
All is selected initially. Changing the select must show only the matching card and
hide the others without removing them from the document. All restores all cards in
their original order. Add one visible <p role="status"> reporting "3 books" or "1 book"
as appropriate, and update it when the selection changes. Put the filter and count
outside the article grid. This round supersedes the earlier no-scripts rule: use one
inline script with event listeners, no event-handler attributes and no external assets.
Return the full updated HTML document in one html code fence."""),
    ("Persist per-book favorites", """Extend the previous Quiet Shelf document.
Keep the status filter and live count, all books and reading notes, and the responsive
grid unchanged. Add exactly one native favorite button with an aria-pressed attribute
per book. It starts unpressed, toggles independently on click, and has a descriptive
accessible name. Changing the status filter must not change a book's favorite state.
Persist each book's favorite state in localStorage and restore it after reloading the
page, including after a favorite has been turned off. All remains the default filter.
Use only inline CSS and JavaScript with event listeners. No external resources or
event-handler attributes. Return the full updated HTML document in one html code fence."""),
)

URL = "https://quiet-shelf-benchmark.invalid/"
POLICY = (
    "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; "
    "connect-src 'none'; base-uri 'none'; form-action 'none'; "
    "sandbox allow-scripts allow-same-origin"
)
BOOKS_BY_STATUS = {
    "reading": "small-hours",
    "up-next": "river-notes",
    "finished": "room-for-rain",
}
FILTER_CHECKS = (
    "Native status filter and options",
    "Default list and status count",
    "Each status shows its book and updates the count",
    "All restores the original list and count",
)
FAVORITE_CHECKS = (
    "Each book has an initially unpressed favorite button",
    "Favorites toggle independently",
    "Selecting another status preserves favorites",
    "Favorites survive a reload using localStorage",
    "Removing one favorite also survives a reload",
)


def visible_books(page):
    return page.locator("main article[data-book]:visible").evaluate_all(
        "(cards) => cards.map(card => card.dataset.book)",
    )


def matches_display(page, expected):
    status = page.locator('[role="status"]:visible')
    count = f"{len(expected)} {'book' if len(expected) == 1 else 'books'}"
    return visible_books(page) == expected and status.count() == 1 and (
        status.inner_text().strip() == count
    )


def grade_filter(page, checks):
    filter_ = page.get_by_role("combobox", name="Status filter", exact=True)
    all_books = list(BOOKS_BY_STATUS.values())
    checks[FILTER_CHECKS[0]] = filter_.count() == 1 and filter_.evaluate(
        """element => element.localName === 'select' && !element.multiple &&
          Array.from(element.options, option => option.value).join(',') === 'all,reading,up-next,finished'""",
    )
    if not checks[FILTER_CHECKS[0]]:
        return
    checks[FILTER_CHECKS[1]] = filter_.input_value() == "all" and matches_display(page, all_books)
    selections = []
    for value, book in BOOKS_BY_STATUS.items():
        filter_.select_option(value)
        selections.append(matches_display(page, [book]))
    checks[FILTER_CHECKS[2]] = all(selections)
    filter_.select_option("all")
    checks[FILTER_CHECKS[3]] = matches_display(page, all_books)


def grade_favorites(page, checks):
    buttons = [
        page.locator(f'article[data-book="{book}"] button[aria-pressed]')
        for book in BOOKS_BY_STATUS.values()
    ]

    def pressed():
        return [button.get_attribute("aria-pressed") for button in buttons]

    checks[FAVORITE_CHECKS[0]] = all(
        button.count() == 1 and button.is_visible() for button in buttons
    ) and pressed() == ["false", "false", "false"]
    if not checks[FAVORITE_CHECKS[0]]:
        return

    empty_store = page.evaluate("JSON.stringify(Object.entries(localStorage).sort())")
    buttons[0].click()
    first = pressed()
    buttons[2].click()
    both = ["true", "false", "true"]
    checks[FAVORITE_CHECKS[1]] = first == ["true", "false", "false"] and pressed() == both

    if checks[FILTER_CHECKS[0]]:
        filter_ = page.get_by_role("combobox", name="Status filter", exact=True)
        filter_.select_option("up-next")
        before = pressed()
        filter_.select_option("all")
        checks[FAVORITE_CHECKS[2]] = before == both and pressed() == both

    stored = page.evaluate("JSON.stringify(Object.entries(localStorage).sort())")
    page.reload(wait_until="load")
    checks[FAVORITE_CHECKS[3]] = stored != empty_store and pressed() == both
    buttons[0].click()
    remaining = ["false", "false", "true"]
    cleared = pressed() == remaining
    page.reload(wait_until="load")
    checks[FAVORITE_CHECKS[4]] = cleared and pressed() == remaining


def grade_interactive(browser, source, stage):
    """Execute only the submitted inline script, with no networked resources."""
    from playwright.sync_api import Error

    checks = dict.fromkeys(FILTER_CHECKS, False)
    if stage >= 5:
        checks.update(dict.fromkeys(FAVORITE_CHECKS, False))
    context = browser.new_context(accept_downloads=False, service_workers="block")
    context.set_default_timeout(2_000)

    def route_document(route):
        if route.request.is_navigation_request() and route.request.url == URL:
            route.fulfill(
                body=source,
                headers={"content-type": "text/html; charset=utf-8", "content-security-policy": POLICY},
            )
        else:
            route.abort()

    try:
        context.route("**/*", route_document)
        page = context.new_page()
        page.goto(URL, wait_until="load")
        grade_filter(page, checks)
        if stage >= 5:
            # Start from the default view even if a faulty filter could not restore it.
            page.reload(wait_until="load")
            grade_favorites(page, checks)
    except Error:
        # Leave incomplete checks false if an expected control cannot be used.
        pass
    finally:
        context.close()
    return checks
