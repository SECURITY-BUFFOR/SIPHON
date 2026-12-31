//! The findings in Polish. A verb would have to agree with the number before it ("1 osoba otworzyła",
//! "5 osób otworzyło"), so numbers stand after a colon.

use super::counting::Given;
use super::texts::{
    ATTACHMENTS, About, BRUTE_FORCE, DEFENCE, HARMFUL_FILE, INTERCEPTION, PASSWORDS, PHISHING,
    PHISHING_FOR_INFORMATION, RESISTANT_MFA, STUFFING, Texts, VALID_ACCOUNTS,
};

const CLICKED: Texts = Texts {
    title: "Pracownicy otworzyli link z fałszywej wiadomości e-mail",
    short_recommendation: "Pokazać pracownikom, jak wyglądają fałszywe wiadomości, i dać im prosty sposób ich zgłaszania.",
    summary: "Liczba osób, które otworzyły link z wiadomości tylko pozornie wysłanej przez zaufanego nadawcę: %people% z %of% (%share%).",
    description: "Zgodnie z ustaleniami ze zleceniodawcą (%company%) wysłano fałszywe wiadomości e-mail z linkiem. Liczba odbiorców: %sent%, liczba osób, które otworzyły link: %people%. Nie wliczono programów, które automatycznie sprawdzają linki.\n\n%table%",
    impact: "Otwarcie linku jest często pierwszym krokiem ataku. Strona, do której prowadzi, może poprosić o hasło, podsunąć szkodliwy plik albo wykorzystać słabość przeglądarki. Atakujący dowiaduje się też, kto czyta takie wiadomości i na nie reaguje.",
    recommendation: "- Regularnie pokazywać pracownikom, jak wyglądają fałszywe wiadomości, także na przykładach z tego testu. Nie wskazywać przy tym konkretnych osób.\n- Odrzucać wiadomości, które bez uprawnienia używają domen organizacji (SPF, DKIM i DMARC), i oznaczać wiadomości przychodzące z zewnątrz.\n- Sprawdzać linki w chwili ich otwarcia i blokować domeny zarejestrowane niedawno.\n- Dać pracownikom jeden prosty sposób zgłaszania wiadomości, na przykład przycisk w programie pocztowym.",
    references: &[PHISHING, DEFENCE],
};

const ATTACHMENT: Texts = Texts {
    title: "Pracownicy otworzyli załącznik fałszywej wiadomości e-mail",
    short_recommendation: "Sprawdzać załączniki przed dostarczeniem i pokazać pracownikom, co oznaczają ostrzeżenia pakietu Office.",
    summary: "Liczba osób, które otworzyły plik z wiadomości tylko pozornie wysłanej przez zaufanego nadawcę: %people% z %of% (%share%).",
    description: "Zgodnie z ustaleniami ze zleceniodawcą (%company%) do fałszywych wiadomości e-mail dołączono pliki. Były nieszkodliwe i tylko informowały o tym, że ktoś je otworzył:\n\n%attachments%\n\nLiczba osób, które otworzyły plik: %people% z %of%. Mogło ich być więcej: Office pokazuje pliki z wiadomości najpierw w widoku chronionym, a dopóki ktoś w nim pozostaje, plik nie może o niczym poinformować. Nie wliczono programów, które automatycznie sprawdzają załączniki.\n\n%table%",
    impact: "W takim pliku atakujący może ukryć szkodliwy program albo formularz, który prosi o hasło. Kto otworzy plik i zamknie ostrzeżenia, wpuszcza atakującego do swojego komputera, a stamtąd często do całej sieci.",
    recommendation: "- Zatrzymywać załączniki, które mogą uruchamiać programy, a pozostałe przed dostarczeniem sprawdzać w zamkniętym środowisku (sandbox).\n- Nadal blokować makra w plikach z internetu i nie wyłączać widoku chronionego w pakiecie Office.\n- Pokazać pracownikom, co oznaczają ostrzeżenia pakietu Office, oraz że żaden uczciwy nadawca nie prosi o ich zamknięcie.\n- Dać pracownikom jeden prosty sposób zgłaszania wiadomości, na przykład przycisk w programie pocztowym.",
    references: &[ATTACHMENTS, HARMFUL_FILE, DEFENCE],
};

const SERVICE: Texts = Texts {
    title: "Pracownicy podali hasło do usługi „%service%”",
    short_recommendation: "Zmienić podane hasła, a logowanie zabezpieczyć kluczami dostępu (passkeys) lub kluczami bezpieczeństwa.",
    summary: "Liczba osób, które wpisały na fałszywej stronie hasło do usługi %service%: %people% z %of% (%share%).",
    description: "Link z wiadomości prowadził do strony, która prosiła o hasło do usługi %service%. Liczba osób, które je tam wpisały: %people% z %of%. Hasła zapisano w postaci zaszyfrowanej, a osoba weryfikująca sprawdza, czy każde z nich jest prawdziwe.\n\n%table%",
    impact: "Mając prawdziwe hasło, atakujący loguje się do usługi %service% jako dany pracownik oraz widzi i może zrobić wszystko to, co on. Kolejne ataki są wtedy łatwiejsze: wiadomość z prawdziwego konta współpracownika budzi zaufanie, a to samo hasło może otwierać inne systemy. Drugi składnik logowania utrudnia atak, ale wiele jego rodzajów można wyłudzić w ten sam sposób.",
    recommendation: "- Zmienić podane hasła, zarówno do usługi %service%, jak i wszędzie tam, gdzie są jeszcze używane, oraz zakończyć otwarte sesje tych kont.\n- Zabezpieczyć usługę %service% drugim składnikiem, którego fałszywa strona nie może przekazać dalej: kluczami dostępu (passkeys) lub kluczami bezpieczeństwa (FIDO2).\n- Wprowadzić menedżer haseł. Nie wypełni on hasła na niewłaściwej stronie.\n- Powiedzieć pracownikom, do kogo zadzwonić po wpisaniu hasła w niewłaściwym miejscu, i dziękować im za taki telefon.",
    references: &[PHISHING, VALID_ACCOUNTS, RESISTANT_MFA],
};

/// When a page asked for a password, but does not say for which service.
const UNNAMED: Texts = Texts {
    title: "Pracownicy podali hasło na fałszywej stronie",
    summary: "Liczba osób, które wpisały hasło na fałszywej stronie: %people% z %of% (%share%).",
    description: "Link z wiadomości prowadził do strony, która prosiła o hasło. Liczba osób, które je tam wpisały: %people% z %of%. Hasła zapisano w postaci zaszyfrowanej, a osoba weryfikująca sprawdza, czy każde z nich jest prawdziwe.\n\n%table%",
    impact: "Mając prawdziwe hasło, atakujący loguje się jako dany pracownik oraz widzi i może zrobić wszystko to, co on. Kolejne ataki są wtedy łatwiejsze: wiadomość z prawdziwego konta współpracownika budzi zaufanie, a to samo hasło może otwierać inne systemy. Drugi składnik logowania utrudnia atak, ale wiele jego rodzajów można wyłudzić w ten sam sposób.",
    recommendation: "- Zmienić podane hasła wszędzie tam, gdzie są używane, i zakończyć otwarte sesje tych kont.\n- Zabezpieczyć logowanie drugim składnikiem, którego fałszywa strona nie może przekazać dalej: kluczami dostępu (passkeys) lub kluczami bezpieczeństwa (FIDO2).\n- Wprowadzić menedżer haseł. Nie wypełni on hasła na niewłaściwej stronie.\n- Powiedzieć pracownikom, do kogo zadzwonić po wpisaniu hasła w niewłaściwym miejscu, i dziękować im za taki telefon.",
    ..SERVICE
};

const CODES: Texts = Texts {
    title: "Kody jednorazowe podano na fałszywej stronie",
    short_recommendation: "Zastąpić kody jednorazowe kluczami dostępu (passkeys) lub kluczami bezpieczeństwa.",
    summary: "Liczba osób, które wpisały kod jednorazowy na fałszywej stronie: %people% z %of% (%share%).",
    description: "Link z wiadomości prowadził do strony, która prosiła o kod jednorazowy, taki jak z aplikacji lub wiadomości SMS. Liczba osób, które go tam wpisały: %people% z %of%. Samych kodów nie zapisano.\n\n%table%",
    impact: "Atakujący, który dostaje kod razem z hasłem, może od razu użyć obu i się zalogować, mimo że wymagany jest drugi składnik. Programy, które robią to automatycznie, są łatwo dostępne.",
    recommendation: "- Zastąpić kody drugim składnikiem, który działa tylko na prawdziwej stronie: kluczami dostępu (passkeys) lub kluczami bezpieczeństwa (FIDO2).\n- Do tego czasu zezwalać na logowanie tylko z urządzeń zarządzanych przez organizację.\n- Powiedzieć pracownikom, że kod jest tak samo tajny jak hasło i wolno go wpisać tylko na stronie, na której zaczęli logowanie.",
    references: &[INTERCEPTION, RESISTANT_MFA],
};

const REUSE: Texts = Texts {
    title: "To samo hasło jest używane do kilku usług",
    short_recommendation: "Podłączyć usługi do jednego centralnego logowania i wprowadzić menedżer haseł.",
    summary: "Liczba osób, które używają tego samego hasła do więcej niż jednej usługi: %people% z %of% osób, których hasło było prawdziwe.",
    description: "Hasła, które okazały się prawdziwe, porównano automatycznie, dla każdej osoby osobno. To samo hasło podano do tych usług:\n\n%services%\n\n%table%",
    impact: "Kto pozna takie hasło, dostaje się do każdej usługi, w której jest takie samo. Wyciek z mało ważnej usługi może więc otworzyć ważną.",
    recommendation: "- Podłączyć usługi do jednego centralnego logowania (single sign-on) z drugim składnikiem, aby pracownicy potrzebowali mniej haseł.\n- Wprowadzić menedżer haseł, aby każde hasło mogło być inne.\n- Porównywać nowe hasła z listami haseł z wycieków i odrzucać te, które się na nich znajdują.",
    references: &[STUFFING, PASSWORDS],
};

const SHORT: Texts = Texts {
    title: "Hasła są krótkie",
    short_recommendation: "Wymagać długich haseł i pozwolić na używanie kilku słów z rzędu.",
    summary: "Liczba osób, których prawdziwe hasło ma mniej niż 12 znaków: %people% z %of%.",
    description: "Długość haseł, które okazały się prawdziwe, zmierzono automatycznie. Żadne z nich nie jest częścią tego raportu.\n\n%table%",
    impact: "Krótkie hasła łatwiej odgadnąć. Gdy ktoś wykradnie zapisane hasła usługi, krótkie pozna też jako pierwsze, nawet jeśli przechowywano tylko ich skróty.",
    recommendation: "- Wymagać co najmniej 15 znaków tam, gdzie hasło jest jedynym zabezpieczeniem, zgodnie z NIST SP 800-63B, i dopuszczać co najmniej 64.\n- Pozwolić na używanie kilku słów z rzędu. Reguły dotyczące znaków specjalnych i regularnych zmian prowadzą do schematów, które łatwo odgadnąć.\n- Odrzucać hasła z list haseł, które wyciekły.\n- Dodać drugi składnik do każdego logowania dostępnego z internetu.",
    references: &[PASSWORDS, BRUTE_FORCE],
};

const DATA: Texts = Texts {
    title: "Pracownicy podali w formularzu informacje wewnętrzne",
    short_recommendation: "Ustalić, co pracownicy mogą mówić obcym i jak sprawdzają, kto pyta.",
    summary: "Liczba osób, które wypełniły formularz na fałszywej stronie: %people% z %of% (%share%).",
    description: "Link z wiadomości prowadził do strony z pytaniami. Liczba osób, które wysłały odpowiedzi: %people% z %of%. Strona pytała o:\n\n%questions%\n\n%table%",
    impact: "Takie odpowiedzi pomagają atakującemu przygotować następny krok. Pokazują, jak ludzie pracują, jakie systemy są w użyciu i kto za co odpowiada. Wiadomość lub rozmowa telefoniczna, w której padają takie szczegóły, znacznie łatwiej budzi zaufanie.",
    recommendation: "- Ustalić, jakie informacje pracownicy mogą przekazywać osobom, których nie znają, i ich o tym poinformować.\n- Zapowiadać prawdziwe ankiety w miejscu niedostępnym dla atakującego, na przykład w intranecie, i zawsze używać do nich tego samego narzędzia.\n- Pokazać pracownikom, jak sprawdzić, kto pyta, na przykład dzwoniąc pod numer, który już znają.",
    references: &[PHISHING_FOR_INFORMATION, DEFENCE],
};

const REPORTING: Texts = Texts {
    title: "Fałszywe wiadomości są zgłaszane późno albo wcale",
    short_recommendation: "Ułatwić zgłaszanie wiadomości i dziękować każdemu, kto to robi.",
    summary: "Ostatecznie wiadomość zgłosiło osób: %people% z %of%.",
    description: "Im wcześniej ktoś zgłosi fałszywą wiadomość, tym wcześniej można ostrzec pozostałych. Wszystkie czasy liczą się od pierwszej wiadomości danej kampanii.\n\n%table%",
    impact: "Do pierwszego zgłoszenia nikt nie może ostrzec pozostałych, zablokować strony ani konta. Przez ten czas atakujący może bez przeszkód używać haseł.",
    recommendation: "- Dać pracownikom jeden prosty sposób zgłaszania wiadomości, na przykład przycisk w programie pocztowym.\n- Dziękować każdemu, kto zgłasza, także tym, którzy najpierw otworzyli link lub coś wpisali. Kto boi się konsekwencji, nic nie powie.\n- Ustalić, kto sprawdza zgłoszenia i co wtedy robi: ostrzega pozostałych, blokuje stronę, zmienia hasła.\n- Ćwiczyć to i mierzyć czas do pierwszego zgłoszenia.",
    references: &[DEFENCE],
};

pub fn of(about: About) -> Texts {
    match about {
        About::Clicked => CLICKED,
        About::Attachment => ATTACHMENT,
        About::Service(Some(_)) => SERVICE,
        About::Service(None) => UNNAMED,
        About::Codes => CODES,
        About::Reuse => REUSE,
        About::Short => SHORT,
        About::Data => DATA,
        About::Reporting => REPORTING,
    }
}

pub fn real(given: Given) -> String {
    match given.real {
        0 if given.unsure + given.to_decide == 0 => "Żadne z tych haseł nie było prawdziwe.".into(),
        0 => String::new(),
        n => format!("Liczba osób, których hasło było prawdziwe: {n}."),
    }
}

pub fn unsure(count: usize) -> String {
    match count {
        0 => String::new(),
        n => {
            format!("Liczba osób, u których nie udało się ustalić, czy hasło było prawdziwe: {n}.")
        }
    }
}

pub fn too_late(late: usize, campaigns: usize) -> String {
    let what = "hasła podano, zanim ktokolwiek zgłosił wiadomość.";
    match (late, campaigns) {
        (_, 1) => format!("Pierwsze {what}"),
        (late, all) if late == all => format!("We wszystkich kampaniach ({all}) {what}"),
        (late, all) => format!("W {late} z {all} kampanii {what}"),
    }
}

pub fn undecided(count: usize) -> String {
    match count {
        0 => String::new(),
        n => format!("Liczba haseł, które czekają jeszcze na ocenę: {n}. Wyniki mogą się zmienić."),
    }
}
