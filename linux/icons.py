"""Makes kit/src/linux/icons.ttf: the small symbols of the suite, under the numbers that Windows' own icon font has
for them. The drawings are Microsoft's Fluent System Icons, which are free under the MIT licence.

icons.py FluentSystemIcons-Regular.ttf FluentSystemIcons-Regular.json OUT
"""
import json
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

NAMES = """
E700 navigation|E701 wifi_1|E702 bluetooth|E705 globe_shield|E706 weather_sunny|E708 weather_moon|E70D chevron_down
E70E chevron_up|E70F edit|E710 add|E711 dismiss|E712 more_horizontal|E713 settings|E714 video|E716 people|E717 call
E718 pin|E71B link|E71D apps_list|E71F zoom_out|E720 mic|E721 search|E722 camera|E723 attach|E727 incognito
E72A arrow_right|E72B arrow_left|E72C arrow_clockwise|E72E lock_closed|E738 subtract|E739 checkbox_unchecked
E73E checkmark|E73F arrow_minimize|E740 arrow_maximize|E744 resize|E749 print|E74A arrow_up
E74B arrow_down|E74C apps_add_in|E74D delete|E74E save|E74F speaker_mute|E750 backspace|E752 keyboard_shift|E753 cloud
E756 window_console|E75C eraser|E765 keyboard|E767 speaker_2|E768 play|E769 pause|E76B chevron_left
E76C chevron_right|E76D highlight|E770 laptop|E771 paint_brush|E774 globe|E776 accessibility|E777 arrow_counterclockwise
E77B person|E77F clipboard_paste|E783 error_circle|E786 play_circle|E787 calendar_ltr|E790 color|E792 save_edit
E793 brightness_high|E799 ratio_one_to_one|E7A1 circle_half_fill|E7A6 arrow_redo|E7A7 arrow_undo|E7A8 crop
E7AD arrow_rotate_clockwise|E7B3 eye|E7B8 archive|E7BA warning|E7C2 arrow_move|E7C3 document|E7C4 window_multiple
E7C9 cursor_hover|E7EF window_shield|E7F0 closed_caption|E7F4 desktop|E7F8 laptop|E7FC games|E809 table_simple
E80A table|E80F home|E81C history|E81E layer|E823 clock|E838 folder_open|E839 router
E83E battery_charge_9|E840 pin|E88E usb_stick|E892 previous|E893 next|E895 arrow_sync|E89A book_open|E89E window_new
E8A0 panel_left|E8A3 zoom_in|E8A7 open|E8AB arrow_swap|E8AC rename|E8AF remote|E8B0 cursor_click|E8B1 arrow_shuffle
E8B2 filmstrip|E8B3 select_all_on|E8B7 folder|E8B9 image|E8BB dismiss|E8C1 translate|E8C6 cut|E8C7 payment
E8C8 copy|E8CB arrow_sort|E8D2 text_font|E8D3 text_color|E8D7 key|E8DB text_italic|E8DC text_underline
E8DD text_bold|E8E2 text_align_right|E8E3 text_align_center|E8E4 text_align_left|E8E5 document_arrow_up|E8E6 select_all_off
E8ED arrow_repeat_1|E8EE arrow_repeat_all|E8EF calculator|E8F1 library|E8F2 chat|E8F7 folder_sync|E8FB checkmark
E8FD text_bullet_list_ltr|E909 globe|E90B music_note_2|E90E panel_bottom|E90F wrench|E912 document_print
E916 timer|E91B image|E921 subtract|E922 maximize|E923 square_multiple|E943 braces|E945 flash|E946 info
E950 developer_board|E962 cursor|E964 tablet|E968 server|E977 desktop_tower|E992 speaker_0|E993 speaker_1
E994 speaker_1|E995 speaker_2|E9A6 page_fit|E9CA temperature|E9CE question_circle|E9D2 data_area|E9D9 pulse
E9E9 options|E9F5 settings|E9F9 document_data|EA18 shield|EA35 save_multiple|EA3A circle|EA8F alert|EB42 drop
EB95 certificate|EB9F image_multiple|EC32 drink_coffee|EC49 top_speed|EC4A top_speed|EC4F music_note_1
EC7A window_dev_tools|ECAA app_generic|ED1A eye_off|ED3C skip_back_10|ED3D skip_forward_30|ED5E ruler|EDA2 hard_drive
EDC6 pen_sparkle|EDE0 text_strikethrough|EE3F lock_shield|EF3C eyedropper|F0AE arrow_download|F158 cube|F196 beaker
F19D scan_camera|F2B7 local_language|F5B0 play|F5EF copy_select
E707 joystick|E715 mail|E71A stop|E71C filter|E71E search|E724 send|E72D share|E734 star|E737 window|E76E emoji
E76F re_order|E772 keyboard_mouse|E778 call_end|E77A pin_off|E785 lock_open|E789 megaphone|E78B window_arrow_up
E7AC apps_list_detail|E7C8 radio_button|E7E6 highlight|E7E8 power|E7F5 speaker_box|E7F6 headphones|E815 tap_single
E81D radio_button|E83F battery_10|E872 wifi_4|E873 wifi_3|E874 wifi_2|E877 phone_vibrate|E88A live|E890 eye
E896 arrow_download|E897 question|E898 arrow_upload|E8A1 news|E8A5 document|E8A9 grid|E8B5 arrow_import|E8BD chat
E8CD plug_disconnected|E8D4 contact_card|E8D6 music_note_2|E8D8 arrow_sync_off|E8DE folder_arrow_right
E8E9 text_font_size|E8EA phone|E8EC tag|E8F4 folder_add|F012 folder_zip|E8F8 person_prohibited|E8FA person_add|E8FE scan
E8FF scan_dash|E90A comment|E917 clock|E928 fingerprint|E958 cd|E95B headset|E97A arrow_reply|E99A bot
E9D5 task_list_ltr|EA39 dismiss_circle|EA80 lightbulb|EA86 puzzle_piece|EA90 document_pdf|EBC6 desktop_arrow_right
EC54 mic_prohibited|ED14 qr_code|EEA1 memory|F08C dark_theme|F0E2 grid|F2A5 alert|F3B1 sign_out|F407 screenshot
F408 lasso|F781 mic_off|F847 arrow_eject
E850 battery_0|E851 battery_1|E852 battery_2|E853 battery_3|E854 battery_4|E855 battery_5|E856 battery_6|E857 battery_7
E858 battery_8|E859 battery_9|E85A battery_charge_0|E85B battery_charge_1|E85C battery_charge_2|E85D battery_charge_3
E85E battery_charge_4|E85F battery_charge_5|E860 battery_charge_6|E861 battery_charge_7|E862 battery_charge_8|EA93 battery_charge_10
"""
# The set leaves more room around its drawings than Windows does.
LARGER = 1.2
SIZES = ["20", "24", "16", "28", "32", "48"]


def main(font, names, out):
    known = json.load(open(names, encoding="utf-8"))
    table, missing = {}, []
    for entry in NAMES.replace("\n", "|").split("|"):
        if not entry.strip():
            continue
        number, name = entry.split()
        found = next((known[key] for size in SIZES if (key := f"ic_fluent_{name}_{size}_regular") in known), None)
        if found is None:
            missing.append(entry)
        else:
            table[int(number, 16)] = found
    if missing:
        sys.exit("not in the set: " + ", ".join(missing))

    font = TTFont(font)
    before = font.getBestCmap()
    options = subset.Options()
    options.glyph_names = options.notdef_outline = options.hinting = False
    options.layout_features = []
    options.name_IDs = [0, 13, 14]
    cutter = subset.Subsetter(options)
    cutter.populate(unicodes=set(table.values()))
    cutter.subset(font)
    after = {number: before[own] for number, own in table.items()}
    for one in font["cmap"].tables:
        one.cmap = dict(after)
    name = font["name"]
    for number, text in [(1, "KSuite Icons"), (2, "Regular"), (4, "KSuite Icons"), (6, "KSuiteIcons")]:
        name.setName(text, number, 3, 1, 0x409)
    # The set says of every drawing that it begins at the very edge, and would be moved there.
    drawings, widths = font["glyf"], font["hmtx"].metrics
    for name in font.getGlyphOrder():
        drawings[name].recalcBounds(drawings)
        widths[name] = widths[name][0], getattr(drawings[name], "xMin", 0)
    # A drawing sits in the middle of its line, however a program sets that.
    unit = font["head"].unitsPerEm = round(font["head"].unitsPerEm / LARGER)
    middle = centre(font)
    top, bottom = round(middle + unit / 2), round(middle - unit / 2)
    font["hhea"].ascent, font["hhea"].descent, font["hhea"].lineGap = top, bottom, 0
    os2 = font["OS/2"]
    os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap = top, bottom, 0
    os2.usWinAscent, os2.usWinDescent = top, -bottom if bottom < 0 else 0
    font.save(out)
    print(len(after), "symbols")


def centre(font):
    """The middle of a symbol that fills its square."""
    glyph = font["glyf"][font.getBestCmap()[0xE739]]
    return (glyph.yMin + glyph.yMax) / 2


main(*sys.argv[1:])
