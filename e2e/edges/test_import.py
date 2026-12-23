"""Importing from another supplement (issue 24): a chapter with parts of it left out, and
one paragraph, into a small supplement that has none of what they name."""
import pytest
from playwright.sync_api import expect

FROM = 'grand-forks/supplement.xml'
INTO = 'north/bandits/supplement.xml'

EMPTY = """<?xml version="1.0" encoding="UTF-8"?>
<supplement type="settlement" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:noNamespaceSchemaLocation="../../../../../schemas/supplement-template-schema.xsd">
    <chapter name="start">
        <chapterTitle>Start</chapterTitle>
        <section name="only">
            <title>Only</title>
            <p>First.</p>
            <p>Last.</p>
        </section>
    </chapter>
    <reference/>
    <chapterOrder>
        <ch name="start"/>
    </chapterOrder>
</supplement>
"""


@pytest.fixture
def into(edge):
    """The small supplement, open, as it was."""
    ui = edge
    if ui.tab(INTO).count():
        ui.tab(INTO).locator('button.close').click()
    path = ui.root / INTO
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(EMPTY, encoding='utf-8')
    ui.side('File system')
    ui.file_menu('', 'Refresh')
    ui.open(INTO)
    return ui


def need(ui, key):
    return ui.modal.locator(f'.import-need[data-need="{key}"]')


def test_import_a_chapter(into, app):
    ui = into
    ui.select('supplement')
    app.queue_pick(ui.root / FROM)
    ui.viewer.get_by_role('button', name='Import chapter…').click()
    ui.dialog_field('Chapter').select_option('tollside', timeout=30_000)
    expect(ui.dialog_field('Name here')).to_have_value('tollside')
    # Without the inn, the warden's box of dialog, or the sidebar.
    ui.modal.get_by_label('The Copper Kettle Inn').uncheck()
    expect(ui.modal.get_by_label('The Copper Kettle is where')).to_be_disabled()
    ui.modal.locator('.import-block', has_text='Two coppers').locator('input').uncheck()
    ui.modal.locator('.import-part', has_text='Toll Disputes').locator('input').uncheck()
    ui.modal.get_by_role('button', name='Next').click()

    # What it names: the toll and the parcel come along, the picture gets a placeholder.
    expect(ui.modal.locator('.import-need')).to_have_count(3)
    image = need(ui, 'image:img-toll-bridge')
    bring, hold = image.get_by_label('Import data element'), image.get_by_label('Replace with placeholder')
    expect(bring).to_be_checked()
    hold.check()
    expect(bring).not_to_be_checked()
    expect(need(ui, 'data:bridgeToll').get_by_label('Import data element')).to_be_checked()
    ui.click_applies(ui.modal.get_by_role('button', name='Import', exact=True))
    expect(ui.current()).to_have_attribute('data-tag', 'chapter')

    root = ui.xml(INTO)
    root = root.getroot() if hasattr(root, 'getroot') else root
    assert [c.get('name') for c in root.findall('chapterOrder/ch')] == ['start', 'tollside']
    ch = root.find('chapter[@name="tollside"]')
    assert [s.get('name') for s in ch.findall('section')] == ['toll-bridge', 'wardens-house']
    assert ch.find('.//dialog') is None and ch.find('sidebar') is None
    assert ch.find('table').get('id') == 'toll-rates'
    assert [p.get('kind') for p in ch.iter('placeholder')] == ['image']
    assert ch.find('.//image') is None
    assert root.find('reference/data[@id="bridgeToll"]').get('value') == '2 cp'
    assert root.find('reference/image') is None
    assert root.find('treasure/parcel').get('number') == '1'
    # The placeholder is a chip, and says so.
    ui.select('section', name='toll-bridge')
    expect(ui.body.locator('.chip-placeholder')).to_have_text(['placeholder'])


def test_import_a_paragraph(into, app):
    ui = into
    ui.select('section', name='only')
    app.queue_pick(ui.root / FROM)
    ui.body.locator('.body-block.para').first.locator('select').first.select_option('import')
    row = ui.modal.locator('.import-block', has_text='The shrine’s keeper teaches')
    row.locator('input').check(timeout=30_000)
    ui.modal.get_by_role('button', name='Next').click()
    spell = need(ui, 'spell:fork-the-current')
    expect(spell.get_by_label('Import data element')).to_be_checked()
    ui.click_applies(ui.modal.get_by_role('button', name='Import', exact=True))
    ps = ui.one(INTO, '//section[@name="only"]').findall('p')
    assert [p.text for p in ps] == ['First.', 'The shrine’s keeper teaches ', 'Last.']
    # The file is one folder deeper here, so its path is too.
    assert ui.one(INTO, '//reference/spell').get('file') == '../../fork-the-current.xml'


def test_only_a_supplement(into, app):
    """A file that isn't a supplement is refused; Cancel in the picker closes the dialog."""
    ui = into
    ui.select('supplement')
    app.queue_pick(ui.root / 'townsfolk.xml')
    ui.viewer.get_by_role('button', name='Import chapter…').click()
    expect(ui.modal.locator('.problem')).to_contain_text('Only a supplement can be imported from', timeout=30_000)
    expect(ui.modal.get_by_role('button', name='Import', exact=True)).to_be_disabled()
    ui.modal.get_by_role('button', name='Cancel').click()
    expect(ui.modal).to_have_count(0)
    app.queue_pick(None)
    ui.viewer.get_by_role('button', name='Import chapter…').click()
    expect(ui.modal).to_have_count(0)
