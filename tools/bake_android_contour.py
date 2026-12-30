"""Bake the independently designed 24x24 SVG sprite to padded white-alpha launcher tiles."""
import argparse
import json
from pathlib import Path
import subprocess
import xml.etree.ElementTree as ET
from PIL import Image, ImageOps
W, TILE, COLS = 2048, 64, 32
NS='http://www.w3.org/2000/svg'
def tag(name): return '{'+NS+'}'+name
def convert(folder, file):
    ET.register_namespace('',NS)
    master=ET.Element(tag('svg'))
    for f in sorted(folder.glob('*.svg'),key=lambda f:f.stem):
        svg=ET.parse(f).getroot()
        assert svg.attrib['viewBox']=='0 0 24 24'
        symbol=ET.SubElement(master,tag('symbol'),id=f.stem,viewBox='0 0 24 24')
        for item in svg:
            assert item.tag in [tag(x) for x in ('path','circle','rect','line','polyline','polygon')]
            assert all(k not in item.attrib and v not in str(item.attrib) for k,v in (('href','url('),('style','javascript:')))
            symbol.append(item)
    ET.ElementTree(master).write(file,encoding='utf-8',xml_declaration=True)
def bake(sprite,out,chrome,work):
    src=ET.parse(sprite).getroot()
    names=[x.attrib['id'] for x in src]
    assert names==sorted(set(names)) and 0<len(names)<=128
    H=((len(names)+COLS-1)//COLS)*TILE
    s=sprite.read_text(encoding='utf-8').split('?>',1)[-1]
    html='<style>body{margin:0;background:#fff;color:#000}.g{display:grid;grid-template-columns:repeat(32,64px)}.g svg{display:block;padding:1px;box-sizing:border-box}</style><div style="width:0;height:0;overflow:hidden">'+s+'</div><div class=g>'+''.join(f'<svg width="64" height="64" viewBox="0 0 24 24"><use href="#{n}"/></svg>' for n in names)+'</div>'
    page=work/'sheet.html';page.write_text(html,encoding='utf8')
    rendered=work/'bake.png'
    subprocess.run([str(chrome),'--headless','--no-first-run','--disable-gpu','--disable-background-networking','--hide-scrollbars','--force-device-scale-factor=1',f'--user-data-dir={work/"profile"}',f'--window-size={W},{H+180}',f'--screenshot={rendered}',page.as_uri()],check=True,timeout=120,capture_output=True)
    luminance=Image.open(rendered).convert('L')
    assert luminance.width==W and luminance.height>=H
    alpha=ImageOps.invert(luminance.crop((0,0,W,H)))
    for i,n in enumerate(names):
        x=i%COLS*TILE;y=i//COLS*TILE
        a=alpha.crop((x,y,x+TILE,y+TILE)); bb=a.getbbox()
        assert bb and min(bb[0],bb[1],TILE-bb[2],TILE-bb[3])>=1,(n,bb)
    rgba=Image.new('RGBA',(W,H),(255,255,255,255));rgba.putalpha(alpha)
    rgba.save(out,optimize=True)
    (work/'names.json').write_text(json.dumps(names),encoding='utf8')
    print(f'{len(names)} glyphs; {W}×{H}; alpha and per-tile bounds validated')
if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('sprite',type=Path);p.add_argument('out',type=Path)
    p.add_argument('--chrome',required=True,type=Path);p.add_argument('--create-sprite',type=Path)
    a=p.parse_args()
    if a.create_sprite: convert(a.create_sprite,a.sprite)
    bake(a.sprite,a.out,a.chrome,Path.cwd())
