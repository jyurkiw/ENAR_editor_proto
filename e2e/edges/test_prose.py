"""The prose editor, past what the story does: a tag picked in Ctrl+K while the paragraph
has unapplied text (it used to apply the paragraph and close the tag's form: issue 8),
and Escape putting the caret back in the box (issue 17)."""
from lxml import etree
from playwright.sync_api import expect

from pages.prose import Prose

SUPP = 'grand-forks/supplement.xml'


def xml_of(el):
    s = etree.tostring(el, encoding='unicode', with_tail=False)
    return s[s.index('>') + 1:s.rindex('<')]


def test_typing_on_through_a_tag(edge, app):
    ui = edge
    ui.open(SUPP)
    ui.select('section', name='mills')
    ui.click_applies(ui.body.locator('.body-block.para').first.get_by_role('button', name='+ ¶ below'))
    row = ui.body.locator('.body-block.para').nth(1)
    p = Prose(ui, row)
    n = len(app.changes())
    p.type('A wet miller is ')
    p.new_tag('cond', 'Condition', text='prone')
    ui.page.keyboard.type(' until helped up, and takes a ')
    p.new_tag('ability', 'Ability check', fields={'stat': 'con', 'skill': 'survival', 'dc': '10'})
    ui.page.keyboard.type(' to stop shivering.')
    ui.page.wait_for_timeout(300)
    assert len(app.changes()) == n, 'something applied before Apply'
    ui.apply(row)
    got = xml_of(ui.one(SUPP, '//section[@name="mills"]').findall('p')[1])
    assert got == ('A wet miller is <condition>prone</condition> until helped up, and takes a '
                   '<skillcheck stat="con" skill="survival" dc="10"/> to stop shivering.'), got


def test_escape_puts_the_caret_back(edge):
    ui = edge
    ui.open(SUPP)
    ui.select('section', name='mills')
    row = ui.body.locator('.body-block.para').first
    p = Prose(ui, row)
    p.focus_end()
    panel = p.generator('cond')
    ui.page.keyboard.press('Escape')
    expect(panel).to_have_count(0)
    expect(p.box).to_be_focused()
    ui.page.keyboard.type(' Typed after Escape.')
    expect(p.box).to_contain_text('Typed after Escape.')
    row.get_by_role('button', name='Revert').click()


def test_escape_closes_the_add_menu(edge):
    ui = edge
    ui.open(SUPP)
    ui.select('reference')
    ui.body.get_by_role('button', name='+ Add ▾').click()
    menu = ui.body.locator('.add-menu')
    expect(menu).to_be_visible()
    ui.page.keyboard.press('Escape')
    expect(menu).to_have_count(0)
    expect(ui.page.locator('.menu-backdrop')).to_have_count(0)


def test_a_new_reference_card_keeps_quick_typing(edge):
    """The new card's Id takes the focus as it appears, not a frame later, so typing at
    once into another of its fields stays there (issue 7)."""
    ui = edge
    ui.open(SUPP)
    ui.select('reference')
    ui.body.get_by_role('button', name='+ Add ▾').click()
    ui.body.locator('.add-menu button', has=ui.page.locator('.ref-kind', has_text='data')).click()
    card = ui.body.locator('[id^="ref-card-new:"]').last
    value = card.locator('input[data-attr=value]')
    value.click()
    ui.page.keyboard.type('typed at once')
    ui.page.wait_for_timeout(300)
    expect(value).to_have_value('typed at once')
    expect(card.locator('input[data-attr=id]')).to_have_value('')
    card.get_by_role('button', name='Discard').click()


def fmt_button(p, name):
    return p.editor.locator('.fmt-bar').get_by_role('button', name=name[0], exact=True)


def new_paragraph(ui, section='mills'):
    ui.open(SUPP)
    ui.select('section', name=section)
    ui.click_applies(ui.body.locator('.body-block.para').first.get_by_role('button', name='+ ¶ below'))
    row = ui.body.locator('.body-block.para').nth(1)
    return row, Prose(ui, row)


def second_p(ui):
    return xml_of(ui.one(SUPP, '//section[@name="mills"]').findall('p')[1])


def test_formatting_buttons_and_keys(edge):
    """Selected text is formatted, and unformatted, by the buttons and the keys (issue 23)."""
    ui = edge
    row, p = new_paragraph(ui)
    p.type('One two three four.')
    p.select('two')
    fmt_button(p, 'Bold').click()
    expect(fmt_button(p, 'Bold')).to_have_attribute('aria-pressed', 'true')
    expect(p.box).to_be_focused()
    p.select('three')
    ui.page.keyboard.press('Control+u')
    ui.page.keyboard.press('Control+i')
    expect(fmt_button(p, 'Underline')).to_have_attribute('aria-pressed', 'true')
    expect(fmt_button(p, 'Bold')).to_have_attribute('aria-pressed', 'false')
    ui.apply(row)
    got = second_p(ui)
    assert got in ('One <b>two</b> <u><i>three</i></u> four.', 'One <b>two</b> <i><u>three</u></i> four.'), got

    # And off again.
    p.select('two')
    ui.page.keyboard.press('Control+b')
    p.select('three')
    fmt_button(p, 'Italic').click()
    ui.apply(row)
    assert second_p(ui) == 'One two <u>three</u> four.', second_p(ui)


def test_formatting_as_you_type(edge):
    """With nothing selected, a format goes on or off for what's typed next; a ref can be
    inside it."""
    ui = edge
    row, p = new_paragraph(ui)
    p.focus_end()
    ui.page.keyboard.type('Plain ')
    fmt_button(p, 'Bold').click()
    expect(fmt_button(p, 'Bold')).to_have_attribute('aria-pressed', 'true')
    ui.page.keyboard.type('loud ')
    ui.page.keyboard.press('Control+b')
    expect(fmt_button(p, 'Bold')).to_have_attribute('aria-pressed', 'false')
    ui.page.keyboard.type('plain.')
    ui.apply(row)
    assert second_p(ui) == 'Plain <b>loud</b> plain.', second_p(ui)


def test_a_global_value(edge):
    """Ctrl+K finds a global value by its id or its text (issue 22)."""
    ui = edge
    row, p = new_paragraph(ui)
    p.type('The ford is ')
    panel = p.generator('4 feet')
    expect(p.gen_item(panel, '4 feet', 'fordDepth')).to_be_visible()
    panel.locator('.gen-search').fill('fordDep')
    p.gen_item(panel, '4 feet', 'global value').click()
    expect(panel).to_have_count(0)
    ui.page.keyboard.type(' deep.')
    expect(p.chips()).to_have_text(['4 feet'])
    ui.apply(row)
    assert second_p(ui) == 'The ford is <dataRef ref="fordDepth" value="value"/> deep.', second_p(ui)
