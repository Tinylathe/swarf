"""Fills a folder with a made-up disk (2.4 GB), for trying Swarf and for pictures: python sample.py FOLDER"""
import os, random, sys, time
random.seed(7); root=sys.argv[1]; now=time.time()
def f(path, mb, days=None, data=None):
    p=os.path.join(root,path); os.makedirs(os.path.dirname(p),exist_ok=True)
    n=max(1,int(mb*1048576))
    with open(p,'wb') as h:
        if data: h.write(data)
        else:
            # Real space on the disk without writing it all.
            os.posix_fallocate(h.fileno(), 0, n) if hasattr(os, 'posix_fallocate') else h.truncate(n)
            h.write(os.urandom(64)); h.seek(n // 2); h.write(os.urandom(64))
    t=now-86400*(days if days is not None else random.expovariate(1/500)); os.utime(p,(t,t))
U='Users/Sam/'
for i in range(38): f(U+f'Pictures/2024 Atlas trip/IMG_{4100+i*3}.jpg', random.uniform(2,5), 600+i/9)
for i in range(26): f(U+f'Pictures/2025 Summer/DSC0{2200+i}.arw', random.uniform(6,9), 170+i/9)
for i in range(9): f(U+f'Pictures/Screenshots/Screenshot {i+1}.png', random.uniform(.3,1.5))
f(U+'Videos/Wedding, full ceremony.mp4', 260, 900); f(U+'Videos/Drone over the lake.mov', 140, 170)
for i in range(6): f(U+f'Videos/Holiday clips/clip {i+1}.mp4', random.uniform(12,40), 175)
f(U+'Downloads/ubuntu-24.04-desktop-amd64.iso', 180, 400); f(U+'Downloads/game-setup.exe', 96, 60)
f(U+'Downloads/photos-backup.zip', 74, 300)
for i in range(22): f(U+f'Downloads/invoice-{i+1:02}.pdf', random.uniform(.2,2))
for a in ['Night Bus','Second Kitchen','Low Tide']:
    for i in range(11): f(U+f'Music/{a}/{i+1:02} Track.flac' if a!='Low Tide' else U+f'Music/{a}/{i+1:02} Track.mp3', random.uniform(5,11) if a!='Low Tide' else 3, 1500)
for i in range(40): f(U+f'Documents/Thesis/chapter-{i%8+1}-v{i//8+1}.docx', random.uniform(.2,1.6), 200+i)
f(U+'Documents/Thesis/dataset.parquet', 62, 220)
for k in range(700): f(U+f'Projects/shop/node_modules/pkg{k%90}/dist/m{k}.js', random.uniform(.002,.09), 40)
f(U+'Projects/shop/.git/objects/pack/pack-91ac.pack', 34, 42)
f(U+'AppData/Local/Packages/cache.vhdx', 210, 2)
for i in range(60): f(U+f'AppData/Local/Browser/Cache/f_{i:06x}', random.uniform(.1,1.5), i/9)
for i in range(14): f(f'Program Files/Studio/bin/module{i}.dll', random.uniform(2,14), 500)
f('Program Files/Studio/studio.exe', 48, 500)
for i in range(120): f(f'Windows/System32/sys{i}.dll', random.uniform(.2,3), 800)
f('Windows/Installer/base.msi', 58, 800); f('pagefile.sys', 150, 0)
for i in range(3):
    d=os.urandom(1048576)*[18,7,3][i]
    names=[['Videos/Holiday clips/beach.mp4','Downloads/beach.mp4','Desktop/beach (1).mp4'],['Documents/scan-of-lease.pdf','Downloads/scan-of-lease.pdf'],['Pictures/2024 Atlas trip/IMG_4200.jpg','Desktop/wallpaper.jpg']][i]
    for j,n in enumerate(names): f(U+n, 0, 500-j*90, d)
