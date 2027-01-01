//! Le brouillage des messages Bluetooth d'une machine Jura, d'après le projet libre
//! Jutta-Proto. Ce n'est pas un secret : la clé est annoncée à tout le voisinage.

const OUTER: [u8; 16] = [14, 4, 3, 2, 1, 13, 8, 11, 6, 15, 12, 7, 10, 5, 0, 9];
const INNER: [u8; 16] = [10, 6, 13, 12, 14, 11, 1, 9, 15, 7, 0, 5, 3, 2, 4, 8];

/// Brouille un message, ou le rend lisible : c'est le même calcul.
pub(crate) fn scrambled(message: &[u8], key: u8) -> Vec<u8> {
    let half = |half: u8, at: usize| {
        // Seul le reste par 16 compte, et un octet le garde.
        #[expect(clippy::cast_possible_truncation, reason = "le calcul se fait par 16")]
        let (at, turn, high) = (at as u8, (at >> 4) as u8, key >> 4);
        let pick = |table: &[u8; 16], index: u8| table[usize::from(index % 16)];
        let first = pick(&OUTER, half.wrapping_add(at).wrapping_add(high));
        let second = pick(&INNER, first.wrapping_add(key).wrapping_add(turn).wrapping_sub(at).wrapping_sub(high));
        let third = pick(&OUTER, second.wrapping_add(high).wrapping_add(at).wrapping_sub(key).wrapping_sub(turn));
        third.wrapping_sub(at).wrapping_sub(high) % 16
    };
    let byte = |(at, byte): (usize, &u8)| half(byte >> 4, 2 * at) << 4 | half(byte & 15, 2 * at + 1);
    message.iter().enumerate().map(byte).collect()
}

/// Brouille une demande, dont le premier octet est toujours la clé.
pub(crate) fn sealed(mut message: Vec<u8>, key: u8) -> Vec<u8> {
    if let Some(first) = message.first_mut() {
        *first = key;
    }
    scrambled(&message, key)
}

/// Le contenu d'une réponse, sans la clé qui prouve qu'elle est bien lue.
pub(crate) fn opened(message: &[u8], key: u8) -> Option<Vec<u8>> {
    let clear = scrambled(message, key);
    let (first, rest) = clear.split_first()?;
    (*first == key).then(|| rest.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Les exemples publiés par Jutta-Proto, tous avec la clé 0x2A.
    #[test]
    fn published_messages_are_written_the_same_way() {
        assert_eq!(sealed(vec![0, 0x7f, 0x80], 0x2a), [0x77, 0x65, 0x6d]);
        assert_eq!(sealed(vec![0, 1], 0x2a), [0x77, 0xe0]);
        assert_eq!(sealed(vec![0, 0], 0x2a), [0x77, 0xe1]);
    }

    #[test]
    fn what_is_scrambled_can_be_read_with_its_key_only() {
        let message: Vec<u8> = (0..60).collect();
        for key in 0..=u8::MAX {
            let sent = sealed(message.clone(), key);
            assert_eq!(opened(&sent, key).unwrap(), message[1..]);
        }
        assert_eq!(opened(&[], 1), None);
        assert_eq!(opened(&[0x77, 0xe0], 0x2b), None);
    }
}
