#!/usr/bin/env python3
"""Archive the exact source URLs/checksums and recipes shipped by Homebrew."""
import argparse, concurrent.futures, hashlib, json, re, shutil, subprocess
from pathlib import Path
from urllib.parse import urlparse
from bundle_macos import closure

ROOT=Path(__file__).resolve().parents[1]

def collect(prefix, destination):
    destination.mkdir(parents=True,exist_ok=True)
    graph=closure([prefix/"bin/ffmpeg",prefix/"bin/ffprobe",prefix/"lib/libmpv.dylib"])
    cellars={}
    for file in graph:
        parts=file.parts
        if "Cellar" not in parts: raise RuntimeError(f"No source provenance: {file.name}")
        i=parts.index("Cellar");cellars[parts[i+1]]=Path(*parts[:i+3])
    # Header-only code is incorporated into native binaries without an LC_LOAD_DYLIB.
    for name in ['vulkan-headers']:
        if (prefix/'opt'/name).exists():cellars[name]=(prefix/'opt'/name).resolve()
    jobs=[];manifest=[]
    for name,cellar in sorted(cellars.items()):
        folder=destination/name;folder.mkdir(exist_ok=True)
        recipe=cellar/".brew"/(name+".rb");shutil.copy2(recipe,folder/"homebrew-formula.rb")
        sbom=json.loads((cellar/"sbom.spdx.json").read_text())
        sources=[p for p in sbom['packages'] if p['SPDXID'].startswith(("SPDXRef-Archive-","SPDXRef-Patch-"))]
        for index,source in enumerate(sources):
            url=source['downloadLocation'];sums=[c['checksumValue'] for c in source.get('checksums',[]) if c['algorithm']=='SHA256']
            filename=urlparse(url).path.split('/')[-1] or 'source';filename=re.sub(r'[^A-Za-z0-9._-]','_',filename)
            item={"component":name,"version":cellar.name,"url":url,"sha256":sums[0] if sums else None,
                  "file":f"{name}/{index}-{filename}","license":source.get('licenseConcluded'),"metadata":source}
            if url.endswith('.git'):
                revision=re.search(r'revision:\s*"([0-9a-f]{40})"',recipe.read_text())
                if not revision: raise RuntimeError(f"Unpinned Git source: {name}")
                item['revision']=revision[1];item['file']=f"{name}/{revision[1]}.tar.gz"
            jobs.append(item);manifest.append(item)
        if name in ('shaderc','libplacebo','glib'):
            seen=set()
            for match in re.finditer(r'resource "([^"]+)" do(.*?)(?=\n\s*resource |\n\s*head do|\n\s*def install|\Z)',recipe.read_text(),re.S):
                resource,body=match.groups()
                if resource in seen:continue
                url=re.search(r'url "([^"]+)"',body)
                revision=re.search(r'revision:\s*"([0-9a-f]{40})"',body)
                checksum=re.search(r'sha256 "([0-9a-f]{64})"',body)
                if not url or not (revision or checksum):continue
                seen.add(resource)
                item={'component':name,'resource':resource,'version':revision[1] if revision else resource,
                      'url':url[1],'sha256':checksum[1] if checksum else None,
                      'file':f'{name}/resources/{resource}.tar.gz','license':None}
                if revision:
                    item['revision']=revision[1]
                jobs.append(item);manifest.append(item)
    # Header-only dependency selected from the Homebrew formula at the libplacebo
    # bottle's build date (2026-10-25); it does not appear in the runtime closure.
    header={'component':'fast_float','version':'8.3.2','url':'https://github.com/fastfloat/fast_float/archive/refs/tags/v8.3.2.tar.gz',
        'sha256':'71bb9e865b888df01351558db5a39586d13ea97ada162156b3a07784d8c1b26b',
        'file':'fast_float/fast_float-8.3.2.tar.gz','license':'Apache-2.0',
        'provenance':'Homebrew formula available at the libplacebo bottle build date'}
    jobs.append(header);manifest.append(header)
    (destination/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    def download(item):
        target=destination/item['file'];url=item['url']
        target.parent.mkdir(parents=True,exist_ok=True)
        if item.get('revision'):
            if item.get('resource') and url.startswith('https://github.com/'):
                url=url.removesuffix('.git')+'/archive/'+item['revision']+'.tar.gz'
                if not target.exists():
                    temp=target.with_suffix('.download')
                    result=subprocess.run(['curl','--fail','--location','--retry','3','--retry-all-errors',url,'-o',str(temp)],capture_output=True,text=True)
                    if result.returncode:return(item['component']+'/'+item['resource'],result.stderr.strip())
                    import tarfile
                    with tarfile.open(temp) as archive:
                        if item['revision'] not in archive.getnames()[0]:raise RuntimeError('Git archive revision mismatch')
                    temp.replace(target)
                item['sha256']=hashlib.sha256(target.read_bytes()).hexdigest()
                return(item['component']+'/'+item['resource'],'downloaded')
            checkout=target.parent/('checkout-'+item['resource'] if item.get('resource') else 'checkout')
            commands=[]
            if not checkout.exists(): commands.append(['git','clone','--no-checkout',url,str(checkout)])
            commands += [['git','-C',str(checkout),'rev-parse',item['revision']+'^{commit}'],
                         ['git','-C',str(checkout),'archive','--format=tar.gz','--prefix=x264/','-o',str(target),item['revision']]]
            for command in commands:
                result=subprocess.run(command,capture_output=True,text=True)
                if result.returncode:return(item['component'],result.stderr.strip())
            item['sha256']=hashlib.sha256(target.read_bytes()).hexdigest()
            return(item['component'],'downloaded')
        if not item['sha256']:return (item['component'],'missing source checksum')
        if target.exists() and hashlib.sha256(target.read_bytes()).hexdigest()==item['sha256']:return (item['component'],'cached')
        temp=target.with_suffix(target.suffix+'.download')
        process=subprocess.run(['curl','--fail','--location','--retry','3','--retry-all-errors','--connect-timeout','15','--max-time','180','--silent','--show-error',url,'-o',str(temp)],capture_output=True,text=True)
        if process.returncode:return (item['component'],process.stderr.strip())
        if hashlib.sha256(temp.read_bytes()).hexdigest()!=item['sha256']:return (item['component'],'SHA256 mismatch')
        temp.replace(target);return (item['component'],'downloaded')
    results=[]
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        for result in pool.map(download,jobs):results.append(result);print(json.dumps(result),flush=True)
    (destination/'download-status.json').write_text(json.dumps(results,indent=2))
    (destination/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')
    if any(status not in ('cached','downloaded') for _,status in results):raise SystemExit(1)

if __name__=='__main__':
    parser=argparse.ArgumentParser();parser.add_argument('--prefix',type=Path,default=Path('/opt/homebrew'))
    parser.add_argument('--out',type=Path,default=ROOT/'release/dependency-sources');args=parser.parse_args();collect(args.prefix,args.out)
