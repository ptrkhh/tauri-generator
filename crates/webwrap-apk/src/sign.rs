//! APK Signature Scheme v2 with an ECDSA P-256 key, and the minimal
//! self-signed X.509 certificate that carries its public key.
//!
//! Format: <https://source.android.com/docs/security/features/apksigning/v2>.
//! v2 accepts ECDSA since API 18; v1 is not needed at minSdk 24.

use ring::digest::{self, SHA256};
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};

use crate::axml::u32_at;
use crate::zip;

pub(crate) const V2_BLOCK_ID: u32 = 0x7109_871a;
pub(crate) const MAGIC: &[u8; 16] = b"APK Sig Block 42";
/// `SIGNATURE_ECDSA_WITH_SHA256`: DER-encoded signature, chunked SHA-256 digest.
pub(crate) const ECDSA_WITH_SHA256: u32 = 0x0201;
const CHUNK: usize = 1 << 20;
/// SubjectPublicKeyInfo up to the key: id-ecPublicKey, prime256v1, then a
/// BIT STRING holding the 65-byte uncompressed point.
const SPKI_P256: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];
/// ecdsa-with-SHA256, 1.2.840.10045.4.3.2.
const OID_ECDSA_SHA256: [u8; 8] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];

pub struct Key {
    pair: EcdsaKeyPair,
    pkcs8: Vec<u8>,
    cert: Vec<u8>,
}

impl Key {
    pub fn generate() -> Result<Key, String> {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
            .map_err(|_| "could not generate a signing key")?;
        let pair = pair(pkcs8.as_ref())?;
        let cert = certificate(&pair)?;
        Ok(Key {
            pair,
            pkcs8: pkcs8.as_ref().to_vec(),
            cert,
        })
    }

    /// The PKCS#8 private key, then the certificate, both DER.
    ///
    /// The certificate is saved rather than remade on load: its ECDSA
    /// signature is randomised, and Android compares signer certificates
    /// byte for byte, so a remade one would make every update fail.
    pub fn save(&self) -> Vec<u8> {
        [&self.pkcs8[..], &self.cert[..]].concat()
    }

    pub fn load(bytes: &[u8]) -> Result<Key, String> {
        let split = der_len(bytes).ok_or("the key file is damaged")?;
        let (pkcs8, cert) = bytes.split_at(split);
        let pair = pair(pkcs8)?;
        let spki = spki(&pair);
        if der_len(cert) != Some(cert.len()) || !cert.windows(spki.len()).any(|w| w == spki) {
            return Err("the key file's certificate does not match its key".into());
        }
        Ok(Key {
            pair,
            pkcs8: pkcs8.to_vec(),
            cert: cert.to_vec(),
        })
    }

    /// The signer certificate (DER), as Android records it.
    pub fn certificate(&self) -> &[u8] {
        &self.cert
    }
}

fn pair(pkcs8: &[u8]) -> Result<EcdsaKeyPair, String> {
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8, &SystemRandom::new())
        .map_err(|e| format!("the signing key is not a P-256 PKCS#8 key: {e}"))
}

fn spki(pair: &EcdsaKeyPair) -> Vec<u8> {
    [&SPKI_P256[..], pair.public_key().as_ref()].concat()
}

/// The total size of the DER element at the start of `b`, if `b` holds it all.
fn der_len(b: &[u8]) -> Option<usize> {
    let first = *b.get(1)? as usize;
    let total = if first < 0x80 {
        2 + first
    } else {
        let n = first & 0x7f;
        if n > 4 {
            return None;
        }
        let len = b
            .get(2..2 + n)?
            .iter()
            .fold(0usize, |acc, &x| acc << 8 | x as usize);
        (2 + n).checked_add(len)?
    };
    (total <= b.len()).then_some(total)
}

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let n = content.len();
    let mut out = vec![tag];
    match n {
        0..=0x7f => out.push(n as u8),
        0x80..=0xff => out.extend([0x81, n as u8]),
        _ => out.extend([0x82, (n >> 8) as u8, n as u8]), // ponytail: certificates stay far below 64 KB
    }
    out.extend_from_slice(content);
    out
}

/// A self-signed X.509 v3 certificate, CN=WebWrap, valid from 2026 with no
/// well-defined end (RFC 5280's 99991231235959Z). Android ignores validity.
fn certificate(pair: &EcdsaKeyPair) -> Result<Vec<u8>, String> {
    let alg = tlv(0x30, &tlv(0x06, &OID_ECDSA_SHA256));
    let cn = [tlv(0x06, &[0x55, 0x04, 0x03]), tlv(0x0c, b"WebWrap")].concat();
    let name = tlv(0x30, &tlv(0x31, &tlv(0x30, &cn)));
    let validity = tlv(
        0x30,
        &[tlv(0x17, b"260101000000Z"), tlv(0x18, b"99991231235959Z")].concat(),
    );
    let spki = spki(pair);
    // A positive, minimally encoded 8-byte serial from the key.
    let mut serial = digest::digest(&SHA256, &spki).as_ref()[..8].to_vec();
    serial[0] = serial[0] & 0x7f | 0x40;
    let version = tlv(0xa0, &tlv(0x02, &[2]));
    let tbs = tlv(
        0x30,
        &[
            version,
            tlv(0x02, &serial),
            alg.clone(),
            name.clone(),
            validity,
            name,
            spki,
        ]
        .concat(),
    );
    let sig = pair
        .sign(&SystemRandom::new(), &tbs)
        .map_err(|_| "could not sign the certificate")?;
    let bits = [&[0u8][..], sig.as_ref()].concat();
    Ok(tlv(0x30, &[tbs, alg, tlv(0x03, &bits)].concat()))
}

/// u32 length prefix, as every v2 field uses.
pub(crate) fn lp(content: &[u8]) -> Vec<u8> {
    [&(content.len() as u32).to_le_bytes()[..], content].concat()
}

/// v2's content digest: SHA-256 over 1 MB chunks of the entries, the
/// central directory and the end record, each chunk hashed as
/// 0xa5 || u32 length || data, then 0x5a || u32 count || chunk digests.
pub(crate) fn content_digest(sections: [&[u8]; 3]) -> Vec<u8> {
    let mut digests = Vec::new();
    let mut count = 0u32;
    for chunk in sections.iter().flat_map(|s| s.chunks(CHUNK)) {
        let mut ctx = digest::Context::new(&SHA256);
        ctx.update(&[0xa5]);
        ctx.update(&(chunk.len() as u32).to_le_bytes());
        ctx.update(chunk);
        digests.extend_from_slice(ctx.finish().as_ref());
        count += 1;
    }
    let mut ctx = digest::Context::new(&SHA256);
    ctx.update(&[0x5a]);
    ctx.update(&count.to_le_bytes());
    ctx.update(&digests);
    ctx.finish().as_ref().to_vec()
}

/// Sign an unsigned APK with v2: insert the APK Signing Block before the
/// central directory and move the end record's pointer past it.
pub fn sign(apk: &[u8], key: &Key) -> Result<Vec<u8>, String> {
    let end = zip::end_record(apk)?;
    let central = u32_at(apk, end + 16)? as usize;
    if central > end {
        return Err("the zip's central directory is out of place".into());
    }
    if central >= 16 && &apk[central - 16..central] == MAGIC {
        return Err("the APK is already signed".into());
    }
    let (entries, rest) = apk.split_at(central);
    let (directory, record) = rest.split_at(end - central);
    // The end record's central-directory offset already is where the block
    // will start, which is what v2 digests.
    let digest = content_digest([entries, directory, record]);

    let digests = lp(&lp(
        &[&ECDSA_WITH_SHA256.to_le_bytes()[..], &lp(&digest)].concat()
    ));
    let signed_data = [digests, lp(&lp(&key.cert)), lp(&[])].concat();
    let sig = key
        .pair
        .sign(&SystemRandom::new(), &signed_data)
        .map_err(|_| "could not sign the APK")?;
    let signatures = lp(&lp(&[
        &ECDSA_WITH_SHA256.to_le_bytes()[..],
        &lp(sig.as_ref()),
    ]
    .concat()));
    let signer = [lp(&signed_data), signatures, lp(&spki(&key.pair))].concat();
    let value = lp(&lp(&signer));

    let mut pair = ((value.len() + 4) as u64).to_le_bytes().to_vec();
    pair.extend_from_slice(&V2_BLOCK_ID.to_le_bytes());
    pair.extend_from_slice(&value);
    let size = (pair.len() + 8 + MAGIC.len()) as u64;
    let block = [&size.to_le_bytes()[..], &pair, &size.to_le_bytes(), MAGIC].concat();

    let moved = u32::try_from(central + block.len()).map_err(|_| "the APK would be over 4 GB")?;
    let mut out = Vec::with_capacity(apk.len() + block.len());
    out.extend_from_slice(entries);
    out.extend_from_slice(&block);
    out.extend_from_slice(directory);
    out.extend_from_slice(record);
    let at = central + block.len() + directory.len() + 16;
    out[at..at + 4].copy_from_slice(&moved.to_le_bytes());
    Ok(out)
}

/// Length-prefixed fields, read without panicking: `verify` reads APKs
/// found in output folders, which may be anything.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    fn u32(&mut self) -> Result<u32, String> {
        let v = u32_at(self.0, 0)?;
        self.0 = &self.0[4..];
        Ok(v)
    }
    fn take(&mut self) -> Result<&'a [u8], String> {
        let n = self.u32()? as usize;
        let item = self.0.get(..n).ok_or("a v2 field is cut short")?;
        self.0 = &self.0[n..];
        Ok(item)
    }
    /// A length-prefixed sequence of length-prefixed items.
    fn seq(&mut self) -> Result<Vec<&'a [u8]>, String> {
        let mut inner = Fields(self.take()?);
        let mut items = Vec::new();
        while !inner.0.is_empty() {
            items.push(inner.take()?);
        }
        Ok(items)
    }
}

/// (algorithm, bytes) from a record of u32 algorithm and a length-prefixed value.
fn record(item: &[u8]) -> Result<(u32, &[u8]), String> {
    let mut f = Fields(item);
    Ok((f.u32()?, f.take()?))
}

/// Verify an APK's v2 signature as made by `sign`: one signer, ECDSA
/// P-256 with SHA-256, a content digest that matches, and a certificate
/// carrying the signer's key. Returns that certificate.
pub fn verify(apk: &[u8]) -> Result<Vec<u8>, String> {
    let end = zip::end_record(apk)?;
    let central = u32_at(apk, end + 16)? as usize;
    if central > end || central < 32 || &apk[central - 16..central] != MAGIC {
        return Err("the APK has no v2 signature".into());
    }
    let u64_at = |at: usize| -> Result<usize, String> {
        let b = apk.get(at..at + 8).ok_or("signing block cut short")?;
        usize::try_from(u64::from_le_bytes(b.try_into().expect("8 bytes")))
            .map_err(|_| "signing block too large".to_string())
    };
    // The size counts the pairs, the size field at the end, and the magic.
    let size = u64_at(central - 24)?;
    if size < 24 {
        return Err("signing block size is wrong".into());
    }
    let block_at = central
        .checked_sub(size)
        .and_then(|n| n.checked_sub(8))
        .ok_or("signing block size is wrong")?;
    if u64_at(block_at)? != size {
        return Err("signing block sizes disagree".into());
    }
    let mut pairs = &apk[block_at + 8..central - 24];
    let mut v2 = None;
    while !pairs.is_empty() {
        let n = pairs
            .get(..8)
            .map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")) as usize)
            .ok_or("signing block pair cut short")?;
        let pair = pairs
            .get(8..8usize.saturating_add(n))
            .filter(|p| p.len() >= 4)
            .ok_or("signing block pair cut short")?;
        if u32_at(pair, 0)? == V2_BLOCK_ID {
            v2 = Some(&pair[4..]);
        }
        pairs = &pairs[8 + n..];
    }
    let signers = Fields(v2.ok_or("the APK has no v2 signature")?).seq()?;
    let [signer] = signers[..] else {
        return Err(format!("the APK has {} v2 signers, not one", signers.len()));
    };
    let mut signer = Fields(signer);
    let signed_data = signer.take()?;
    let signatures = signer.seq()?;
    let public_key = signer.take()?;

    let mut data = Fields(signed_data);
    let digests = data.seq()?;
    let certs = data.seq()?;
    let digest = digests
        .iter()
        .map(|d| record(d))
        .find(|r| matches!(r, Ok((ECDSA_WITH_SHA256, _))))
        .ok_or("no ECDSA SHA-256 digest")??
        .1;
    let signature = signatures
        .iter()
        .map(|s| record(s))
        .find(|r| matches!(r, Ok((ECDSA_WITH_SHA256, _))))
        .ok_or("no ECDSA SHA-256 signature")??
        .1;
    let point = public_key
        .strip_prefix(&SPKI_P256[..])
        .filter(|p| p.len() == 65)
        .ok_or("not a P-256 key")?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_ASN1, point)
        .verify(signed_data, signature)
        .map_err(|_| "the v2 signature does not verify")?;

    let mut record_copy = apk[end..].to_vec();
    record_copy[16..20].copy_from_slice(&(block_at as u32).to_le_bytes());
    if content_digest([&apk[..block_at], &apk[central..end], &record_copy]) != digest {
        return Err("the APK's contents do not match its v2 digest".into());
    }
    let cert = certs.first().ok_or("no signer certificate")?;
    if !cert.windows(public_key.len()).any(|w| w == public_key) {
        return Err("the signer certificate does not carry the signing key".into());
    }
    Ok(cert.to_vec())
}

/// What a v2 signature says, read back the way a verifier reads it.
#[cfg(test)]
pub(crate) struct V2 {
    pub block_at: usize,
    pub signed_data: Vec<u8>,
    /// (algorithm, digest) pairs from the signed data.
    pub digests: Vec<(u32, Vec<u8>)>,
    pub certs: Vec<Vec<u8>>,
    /// (algorithm, signature) pairs.
    pub signatures: Vec<(u32, Vec<u8>)>,
    pub public_key: Vec<u8>,
}

#[cfg(test)]
pub(crate) fn read_v2(apk: &[u8]) -> V2 {
    fn take<'a>(b: &mut &'a [u8]) -> &'a [u8] {
        let n = u32::from_le_bytes(b[..4].try_into().unwrap()) as usize;
        let (item, rest) = b[4..].split_at(n);
        *b = rest;
        item
    }
    fn seq(mut b: &[u8]) -> Vec<&[u8]> {
        let mut out = Vec::new();
        while !b.is_empty() {
            out.push(take(&mut b));
        }
        out
    }
    let end = zip::end_record(apk).unwrap();
    let central = u32_at(apk, end + 16).unwrap() as usize;
    assert_eq!(&apk[central - 16..central], MAGIC);
    let size = u64::from_le_bytes(apk[central - 24..central - 16].try_into().unwrap()) as usize;
    let block_at = central - size - 8;
    let mut pairs = &apk[block_at + 8..central - 24];
    let mut value = None;
    while !pairs.is_empty() {
        let n = u64::from_le_bytes(pairs[..8].try_into().unwrap()) as usize;
        let id = u32::from_le_bytes(pairs[8..12].try_into().unwrap());
        if id == V2_BLOCK_ID {
            value = Some(&pairs[12..8 + n]);
        }
        pairs = &pairs[8 + n..];
    }
    let signers = seq(take(&mut value.expect("no v2 block")));
    assert_eq!(signers.len(), 1);
    let mut signer = signers[0];
    let signed_data = take(&mut signer);
    let signatures = take(&mut signer);
    let public_key = take(&mut signer);
    let mut sd = signed_data;
    let pairs = |b: &[u8]| {
        seq(b)
            .into_iter()
            .map(|mut r| {
                let alg = u32::from_le_bytes(r[..4].try_into().unwrap());
                r = &r[4..];
                (alg, take(&mut r).to_vec())
            })
            .collect::<Vec<_>>()
    };
    let digests = pairs(take(&mut sd));
    let certs = seq(take(&mut sd)).into_iter().map(<[u8]>::to_vec).collect();
    V2 {
        block_at,
        signed_data: signed_data.to_vec(),
        digests,
        certs,
        signatures: pairs(signatures),
        public_key: public_key.to_vec(),
    }
}

/// The digest v2 signs, recomputed from a signed APK.
#[cfg(test)]
pub(crate) fn recompute_digest(apk: &[u8], block_at: usize) -> Vec<u8> {
    let end = zip::end_record(apk).unwrap();
    let central = u32_at(apk, end + 16).unwrap() as usize;
    let mut record = apk[end..].to_vec();
    record[16..20].copy_from_slice(&(block_at as u32).to_le_bytes());
    content_digest([&apk[..block_at], &apk[central..end], &record])
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1};

    const AOSP_SIGNED: &[u8] = include_bytes!("../tests/fixtures/v2-only-rsa-sha256.apk");

    #[test]
    fn digest_matches_an_aosp_signed_apk() {
        let v2 = read_v2(AOSP_SIGNED);
        // 0x0103: RSASSA-PKCS1-v1_5 with the same chunked SHA-256 digest.
        let (alg, signed) = &v2.digests[0];
        assert_eq!(*alg, 0x0103);
        assert_eq!(&recompute_digest(AOSP_SIGNED, v2.block_at), signed);
    }

    #[test]
    fn signs_and_verifies() {
        let key = Key::generate().unwrap();
        let mut entry = zip::Entry {
            name: "a".into(),
            method: zip::STORED,
            flags: 0,
            time: 0,
            date: 0x21,
            crc: 0,
            size: 0,
            data: Vec::new(),
        };
        entry.put(b"hello");
        let unsigned = zip::write(&[entry]).unwrap();
        let apk = sign(&unsigned, &key).unwrap();
        assert_eq!(zip::read(&apk).unwrap()[0].content().unwrap(), b"hello");

        let v2 = read_v2(&apk);
        assert_eq!(
            v2.digests,
            vec![(ECDSA_WITH_SHA256, recompute_digest(&apk, v2.block_at))]
        );
        assert_eq!(v2.certs, vec![key.certificate().to_vec()]);
        assert_eq!(v2.public_key, spki(&key.pair));
        let (alg, sig) = &v2.signatures[0];
        assert_eq!(*alg, ECDSA_WITH_SHA256);
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key.pair.public_key().as_ref())
            .verify(&v2.signed_data, sig)
            .unwrap();
        // The certificate is self-signed by the same key.
        // Certificate = SEQUENCE { TBS, algorithm (12 bytes), BIT STRING { 00, signature } }.
        let cert = &v2.certs[0];
        let header = if cert[1] < 0x80 {
            2
        } else {
            2 + (cert[1] & 0x7f) as usize
        };
        let body = &cert[header..];
        let tbs = &body[..der_len(body).unwrap()];
        let bits = &body[tbs.len() + 12..];
        assert_eq!(&bits[..1], &[0x03]);
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, key.pair.public_key().as_ref())
            .verify(tbs, &bits[3..])
            .unwrap();
        assert!(sign(&apk, &key).is_err(), "signing twice is refused");
        assert_eq!(verify(&apk).unwrap(), key.certificate());
        let mut tampered = apk.clone();
        tampered[40] ^= 1; // inside the entry's data
        assert!(verify(&tampered).is_err());
        assert!(verify(&unsigned).is_err());
        assert!(verify(AOSP_SIGNED).is_err(), "RSA signers are not ours");
        for cut in [0, 30, apk.len() / 2, apk.len() - 1] {
            let _ = verify(&apk[..cut]); // never panics
        }
    }

    #[test]
    fn key_survives_save_and_load() {
        let key = Key::generate().unwrap();
        let again = Key::load(&key.save()).unwrap();
        assert_eq!(again.certificate(), key.certificate());
        assert_eq!(again.save(), key.save());
        let other = Key::generate().unwrap();
        let mixed = [&key.pkcs8[..], &other.cert[..]].concat();
        assert!(Key::load(&mixed).is_err());
        let saved = key.save();
        for cut in [0, 1, 50, saved.len() - 1] {
            assert!(Key::load(&saved[..cut]).is_err(), "cut at {cut}");
        }
    }
}
