"""Builds the offline harness crate: copies the dependency-free modules and a de-`thiserror`ed
copy of error.rs (the derive is replaced by a hand-written Display). Used by offline-harness.sh.
If error.rs starts using another external crate, this script fails loudly in the rustc step."""
import sys,re,shutil,os
R,H=sys.argv[1],sys.argv[2]
shutil.rmtree(H+'/src',ignore_errors=True); os.makedirs(H+'/src')
e=open(R+'/src/error.rs').read()
e=e.replace('#[derive(Debug, thiserror::Error)]','#[derive(Debug)]')
e=re.sub(r'^\s*#\[error\(.*\)\]\n','',e,flags=re.M)
e=re.sub(r'^\s*#\[source\]\n','',e,flags=re.M)
i=e.index('impl From<reqwest::Error>'); j=e.index('/// `result.context')
e=e[:i]+e[j:]
e+='''
impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { match self {
        Self::Cancelled => write!(f,"operation cancelled"),
        Self::Network(m) => write!(f,"network error: {m}"),
        Self::HttpStatus{url,status} => write!(f,"{url} answered HTTP {status}"),
        Self::ChecksumMismatch{file,expected,actual} => write!(f,"checksum mismatch for {file}: expected {expected}, got {actual}"),
        Self::NoSpace{path,needed,available} => write!(f,"not enough free space in {}: {} needed, {} available", path.display(), format_bytes(*needed), format_bytes(*available)),
        Self::Io{context,source} => write!(f,"{context}: {source}"),
        Self::ChunksFailed{failed,first} => write!(f,"{failed} chunk(s) could not be downloaded; first error: {first}"),
        Self::UnsupportedArchive(m) => write!(f,"unsupported archive: {m}"),
        Self::Archive(m) => write!(f,"could not read archive: {m}"),
        Self::InvalidData(m) => write!(f,"unexpected data from the server: {m}"),
        Self::Incomplete(m) => write!(f,"{m}"),
    } }
}
impl std::error::Error for InstallError {}
'''
open(H+'/src/error.rs','w').write(e)
mods=sys.argv[3:]
for m in mods: shutil.copy(f'{R}/src/{m}.rs',f'{H}/src/{m}.rs')
open(H+'/src/lib.rs','w').write('#![allow(dead_code)]\npub mod error;\n'+''.join(f'pub mod {m};\n' for m in mods))
