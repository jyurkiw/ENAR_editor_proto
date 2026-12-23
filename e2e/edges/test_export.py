"""The toolbar's Export PDF: the compiler's --pdf build of the open file, beside it."""
from playwright.sync_api import expect

SUPP = 'grand-forks/supplement.xml'
BUILD = 300_000


def export(ui):
    ui.page.locator('.toolbar').get_by_role('button', name='Export PDF').click()


def test_export_a_supplement(edge):
    ui = edge
    button = ui.page.locator('.toolbar').get_by_role('button', name='Export PDF')
    expect(button).to_be_disabled()                     # no file open
    ui.open(SUPP)
    export(ui)
    done = ui.page.locator('.export-modal')
    expect(done).to_be_visible(timeout=BUILD)
    expect(done.locator('li').first).to_have_text('supplement.pdf')
    pdf = ui.root / 'grand-forks' / 'supplement.pdf'
    assert pdf.read_bytes()[:5] == b'%PDF-' and pdf.stat().st_size > 10_000
    assert (ui.root / 'grand-forks' / 'supplement_datasheet.txt').is_file()
    done.get_by_role('button', name='OK').click()
    ui.open('fork-the-current.xml')                     # a spell file: the compiler doesn't print those
    expect(button).to_be_disabled()


def test_export_says_why_not(edge):
    """A build the compiler refuses shows its own reason."""
    ui = edge
    ui.open(SUPP)
    spell = ui.root / 'fork-the-current.xml'
    text = spell.read_bytes()
    spell.unlink()
    try:
        export(ui)
        err = ui.page.locator('.error-modal')
        expect(err).to_contain_text("The PDF wasn't made", timeout=BUILD)
        expect(err).to_contain_text('fork-the-current.xml')
        err.get_by_role('button', name='OK').click()
    finally:
        spell.write_bytes(text)
