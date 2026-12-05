# Datumesh units

Status: part of `spec-0.7.3` (changed in `spec-0.7.3`: the SI units with their prefixes, the tonnes, the week, month and year of time, fixed symbols for areas, volumes and energy, and `ppm` and `ppb`, sections 2.3, 2.5 to 2.7; changed in `spec-0.6.2`: the literals `shares` and `pure`, a rate per `shares`, and a resolved rate as a whole-unit argument value), normative. SPEC.md section 7.1 says where units appear; this document says which units exist.

A function declares the unit of every number it takes or returns. The unit lives in the function's signature, so the function hash commits to it and every receipt inherits it through `cell.fn_hash`. A receipt never carries a unit itself.

Three rules hold throughout:

- **The list is closed.** A unit is valid only if this document lists it. Anything else fails with `E_CANON_UNIT`. The list is extended only by revisions of the specification, never by publishers.
- **Units are compared byte for byte, never parsed.** `degC` and `°C` are different strings, and only `degC` is on the list. `kWh` is one unit, not `k` × `W` × `h`. No verifier converts between units or checks dimensions.
- **There is no unit grammar** beyond the two fixed patterns in sections 2.4 (indices) and 1 (rates). The prefix rule of section 2.5 says how the list was written, not how a unit is read: every prefixed unit is a string of its own in a block below, and a verifier compares strings.

The fenced blocks tagged `units-…` below are the machine-readable list. `tools/canon.py` reads them, and the verifier libraries embed copies of them.

## 1. Forms in a signature

A unit in a signature is one of three JSON forms:

| Form | Example | Meaning |
|---|---|---|
| Literal | `"degC"` | A unit from section 2. |
| Argument reference | `{"arg": "currency"}` | The unit is the value of the named argument. |
| Rate | `{"of": "USD", "per": {"arg": "base"}}` | Units of `of` per one unit of `per`. |

- An **argument reference** names an argument of the same signature whose type is `string`. The descriptor check is only that: the argument exists and is a string (`E_CANON_UNIT` otherwise). A name that is not an argument of the signature, whether or not it is a well-formed name (`{"arg": "Bad"}`), is `E_CANON_UNIT`. By convention such an argument holds a currency or unit code, and the publisher documents it as one.
- A **rate** has exactly the members `of` and `per`. `of` is a currency code from section 2.1 or an argument reference. `per` is a currency code, the literal `shares` (section 2.3), or an argument reference. Rates of other units, and rates of rates, cannot be written. Because rates have this one form, the string `"USD/EUR"` is not a unit, and neither is `"USD/shares"`.
- A literal is a JSON string, a reference is an object with exactly the member `arg` whose value is a string, and a rate is an object with exactly `of` and `per`, each a string or a reference. Any other JSON shape is `E_SCHEMA`, and is found while checking the descriptor's structure, before any canonical-form check (SPEC.md 7).

Examples:

```json
{"type": "number", "unit": {"of": {"arg": "quote"}, "per": {"arg": "base"}}}
{"type": "number", "unit": {"of": {"arg": "quote"}, "per": "EUR"}}
{"type": "number", "unit": {"of": "USD", "per": "shares"}}
{"type": "number", "unit": {"arg": "base"}, "valid": false}
{"type": "number", "unit": "index:2015=100"}
```

## 2. Literal units

### 2.1 Currencies

A currency code denotes an amount of money in that currency. The list contains ISO 4217 List One, as published on 2026-09-17, without `XXX` ("no currency"):

```units-currency
AED AFN ALL AMD AOA ARS AUD AWG AZN BAM BBD BDT BHD BIF BMD BND BOB BOV BRL BSD
BTN BWP BYN BZD CAD CDF CHE CHF CHW CLF CLP CNY COP COU CRC CUP CVE CZK DJF DKK
DOP DZD EGP ERN ETB EUR FJD FKP GBP GEL GHS GIP GMD GNF GTQ GYD HKD HNL HTG HUF
IDR ILS INR IQD IRR ISK JMD JOD JPY KES KGS KHR KMF KPW KRW KWD KYD KZT LAK LBP
LKR LRD LSL LYD MAD MDL MGA MKD MMK MNT MOP MRU MUR MVR MWK MXN MXV MYR MZN NAD
NGN NIO NOK NPR NZD OMR PAB PEN PGK PHP PKR PLN PYG QAR RON RSD RUB RWF SAR SBD
SCR SDG SEK SGD SHP SLE SOS SRD SSP STN SVC SYP SZL THB TJS TMT TND TOP TRY TTD
TWD TZS UAH UGX USD USN UYI UYU UYW UZS VED VES VND VUV WST XAD XAF XAG XAU XBA
XBB XBC XBD XCD XCG XDR XOF XPD XPF XPT XSU XTS XUA YER ZAR ZMW ZWG
```

It also contains these withdrawn codes, because historical European Central Bank reference rates use them:

```units-currency
BGN CYP EEK GRD HRK LTL LVL MTL ROL SIT SKK TRL
```

A code that leaves List One stays on this list, because receipts that use it remain valid forever.

### 2.2 Physical units

The seven SI base units, plus the other units listed here, written with their standard symbols in ASCII:

```units-physical
m kg s A K mol cd
degC m/s W kWh
mm cm km/h hPa W/m2
min h d km deg
```

| Unit | Quantity |
|---|---|
| `m` | metre |
| `kg` | kilogram |
| `s` | second |
| `A` | ampere |
| `K` | kelvin |
| `mol` | mole |
| `cd` | candela |
| `degC` | degree Celsius (a temperature, not a temperature difference) |
| `m/s` | metre per second, as one fixed symbol |
| `W` | watt |
| `kWh` | kilowatt-hour |
| `mm` | millimetre |
| `cm` | centimetre |
| `km/h` | kilometre per hour, as one fixed symbol |
| `hPa` | hectopascal |
| `W/m2` | watt per square metre, as one fixed symbol (ASCII `2`, not `²`) |
| `min` | minute (60 s) |
| `h` | hour (3600 s) |
| `d` | day (86400 s); also the unit of a difference between two dates |
| `km` | kilometre |
| `deg` | degree of angle, π/180 radians; radians are dimensionless (`1`) |

`min`, `h`, `d`, `km` and `deg` were added in `spec-0.4.0` for the formula dialect (SPEC.md 15):
durations for instant arithmetic and lookup bounds, distances, and angles for the trigonometric
functions and `haversine`. A day is
86400 seconds: instants have no leap seconds (SPEC.md 3.3).

`mm` and `m` are different units, not two spellings of one: a value in `mm` is written in millimetres. Choose the unit the source publishes in.

### 2.3 Ratios and counts

```units-ratio
percent permille bp 1 count shares pure
```

Since `spec-0.7.3`:

```units-ratio
ppm ppb
```

| Unit | Meaning |
|---|---|
| `percent` | Parts per hundred: `2.5` means 2.5 %. |
| `permille` | Parts per thousand: `25` means 2.5 %. |
| `bp` | Basis points, parts per ten thousand: `25` means 0.25 %. |
| `1` | A dimensionless quantity that is none of the others, such as a ratio of like quantities or a coefficient. |
| `count` | A number of things. |
| `shares` | Shares: a number of shares of the issuer's equity, as a securities filing counts them. The plural is XBRL's spelling, kept as filed. It is the only count that may be the `per` side of a rate (section 3): `{"of": "USD", "per": "shares"}` is money per share. |
| `pure` | Dimensionless: a pure number, XBRL's `pure`: a ratio of two amounts of one unit. It is a different string from `1`, because units are compared byte for byte and a verifier never converts. The two have the same meaning, and `pure` exists so that relays keep the filed spelling. |
| `ppm` | Parts per million (since `spec-0.7.3`): `420` means 420 parts in 10^6, the way a concentration of CO2 in air is published. UCUM writes `[ppm]`; the spelling here follows `percent`. |
| `ppb` | Parts per billion, 10^9 (since `spec-0.7.3`). |

Parts per trillion are not listed: `ppt` means 10^-12 in one usage and 10^-3 (parts per thousand) in another, and `permille` already says the second.

A **counting number** that is a quantity of things, such as a population, may be a `number` in `count`, or (since `spec-0.7.3`) a value of the type `integer` (SPEC.md 3), which takes no unit at all.

### 2.4 Indices

An index is written `index:<period>=<value>`: the index equals `<value>` in `<period>`.

```
index-unit   = "index:" index-period "=" index-value     ; at most 64 characters
index-period = year [ "-" month [ "-" day ] ]           ; YYYY, YYYY-MM or YYYY-MM-DD
index-value  = number, greater than 0                   ; SPEC.md 3.1
```

The period is a real calendar year, month or day, in the forms of SPEC.md 3.2: years `0001` to `9999`, so `index:0000=100` is not a unit. The value is a canonical number greater than zero. An index unit is a literal: it can be written wherever a literal can, but not as a side of a rate. A string that starts `index:` and breaks any of these rules, or is longer than 64 characters, is `E_CANON_UNIT`. Examples: `index:2015=100` (UK CPI), `index:1984-01-03=1000` (an equity index based on one day).

### 2.5 SI units with prefixes

Since `spec-0.7.3`. A literal is listed when it is one of the 24 **atoms** below, alone or after one of UCUM's 20 **SI prefixes**, spelled as UCUM's case-sensitive form spells it. Mass takes its prefixes on `g`, so `kg` is `k` + `g` (as in UCUM), and no prefix goes on `kg`: `Gkg` is not a unit, `Tg` is.

| Prefix | Name | Factor | | Prefix | Name | Factor |
|---|---|---|---|---|---|---|
| `Y` | yotta | 10^24 | | `d` | deci | 10^-1 |
| `Z` | zetta | 10^21 | | `c` | centi | 10^-2 |
| `E` | exa | 10^18 | | `m` | milli | 10^-3 |
| `P` | peta | 10^15 | | `u` | micro | 10^-6 |
| `T` | tera | 10^12 | | `n` | nano | 10^-9 |
| `G` | giga | 10^9 | | `p` | pico | 10^-12 |
| `M` | mega | 10^6 | | `f` | femto | 10^-15 |
| `k` | kilo | 10^3 | | `a` | atto | 10^-18 |
| `h` | hecto | 10^2 | | `z` | zepto | 10^-21 |
| `da` | deca | 10^1 | | `y` | yocto | 10^-24 |

Micro is `u`, UCUM's ASCII spelling (`um`, `ug`, `us`), never `µ`.

| Atom | Name | Quantity | | Atom | Name | Quantity |
|---|---|---|---|---|---|---|
| `m` | metre | length | | `C` | coulomb | electric charge |
| `g` | gram | mass | | `V` | volt | voltage |
| `s` | second | time | | `F` | farad | capacitance |
| `A` | ampere | electric current | | `Ohm` | ohm | resistance |
| `K` | kelvin | temperature | | `Wb` | weber | magnetic flux |
| `mol` | mole | amount of substance | | `lm` | lumen | luminous flux |
| `cd` | candela | luminous intensity | | `lx` | lux | illuminance |
| `Hz` | hertz | frequency | | `Bq` | becquerel | activity |
| `N` | newton | force | | `Gy` | gray | absorbed dose |
| `Pa` | pascal | pressure | | `Sv` | sievert | dose equivalent |
| `J` | joule | energy | | `kat` | katal | catalytic activity |
| `W` | watt | power | | `L` | litre | volume |

The product is 504 strings, all distinct. Twelve of them were already listed in section 2.2 (`m`, `kg`, `s`, `A`, `K`, `mol`, `cd`, `W`, `mm`, `cm`, `km`, `hPa`); the block holds the other 492, one line per atom:

```units-si
Ym Zm Em Pm Tm Gm Mm hm dam dm um nm pm fm am zm ym
g Yg Zg Eg Pg Tg Gg Mg hg dag dg cg mg ug ng pg fg ag zg yg
Ys Zs Es Ps Ts Gs Ms ks hs das ds cs ms us ns ps fs as zs ys
YA ZA EA PA TA GA MA kA hA daA dA cA mA uA nA pA fA aA zA yA
YK ZK EK PK TK GK MK kK hK daK dK cK mK uK nK pK fK aK zK yK
Ymol Zmol Emol Pmol Tmol Gmol Mmol kmol hmol damol dmol cmol mmol umol nmol pmol fmol amol zmol ymol
Ycd Zcd Ecd Pcd Tcd Gcd Mcd kcd hcd dacd dcd ccd mcd ucd ncd pcd fcd acd zcd ycd
Hz YHz ZHz EHz PHz THz GHz MHz kHz hHz daHz dHz cHz mHz uHz nHz pHz fHz aHz zHz yHz
N YN ZN EN PN TN GN MN kN hN daN dN cN mN uN nN pN fN aN zN yN
Pa YPa ZPa EPa PPa TPa GPa MPa kPa daPa dPa cPa mPa uPa nPa pPa fPa aPa zPa yPa
J YJ ZJ EJ PJ TJ GJ MJ kJ hJ daJ dJ cJ mJ uJ nJ pJ fJ aJ zJ yJ
YW ZW EW PW TW GW MW kW hW daW dW cW mW uW nW pW fW aW zW yW
C YC ZC EC PC TC GC MC kC hC daC dC cC mC uC nC pC fC aC zC yC
V YV ZV EV PV TV GV MV kV hV daV dV cV mV uV nV pV fV aV zV yV
F YF ZF EF PF TF GF MF kF hF daF dF cF mF uF nF pF fF aF zF yF
Ohm YOhm ZOhm EOhm POhm TOhm GOhm MOhm kOhm hOhm daOhm dOhm cOhm mOhm uOhm nOhm pOhm fOhm aOhm zOhm yOhm
Wb YWb ZWb EWb PWb TWb GWb MWb kWb hWb daWb dWb cWb mWb uWb nWb pWb fWb aWb zWb yWb
lm Ylm Zlm Elm Plm Tlm Glm Mlm klm hlm dalm dlm clm mlm ulm nlm plm flm alm zlm ylm
lx Ylx Zlx Elx Plx Tlx Glx Mlx klx hlx dalx dlx clx mlx ulx nlx plx flx alx zlx ylx
Bq YBq ZBq EBq PBq TBq GBq MBq kBq hBq daBq dBq cBq mBq uBq nBq pBq fBq aBq zBq yBq
Gy YGy ZGy EGy PGy TGy GGy MGy kGy hGy daGy dGy cGy mGy uGy nGy pGy fGy aGy zGy yGy
Sv YSv ZSv ESv PSv TSv GSv MSv kSv hSv daSv dSv cSv mSv uSv nSv pSv fSv aSv zSv ySv
kat Ykat Zkat Ekat Pkat Tkat Gkat Mkat kkat hkat dakat dkat ckat mkat ukat nkat pkat fkat akat zkat ykat
L YL ZL EL PL TL GL ML kL hL daL dL cL mL uL nL pL fL aL zL yL
```

**Case is meaning.** `MW` is a megawatt and `mW` a milliwatt; `Mg` is a megagram (a tonne) and `mg` a milligram; `A` is the ampere and `a` (section 2.6) the year. Each is a different string and a different unit, as in UCUM and SI.

### 2.6 Tonnes, time, areas, volumes and energy

Since `spec-0.7.3`.

```units-tonne
t kt Mt Gt
```

```units-time
wk mo a
```

```units-fixed
m2 km2 m3 ha Wh MWh GWh TWh PWh
```

| Unit | Meaning |
|---|---|
| `t` | tonne, 1000 kg (UCUM `t`) |
| `kt` | kilotonne, 10^6 kg |
| `Mt` | megatonne, 10^9 kg: the unit of national emissions statistics ("million tonnes") |
| `Gt` | gigatonne, 10^12 kg |
| `wk` | week, 7 d (UCUM `wk`) |
| `mo` | month, a twelfth of `a` (UCUM `mo`, the mean Julian month): a **duration**, never a calendar month |
| `a` | year, 365.25 d (UCUM `a`, which is `a_j`, the Julian year): a **duration**, such as a lifetime or an age, never a calendar year |
| `m2` | square metre, as one fixed symbol (ASCII `2`) |
| `km2` | square kilometre |
| `m3` | cubic metre |
| `ha` | hectare, 10^4 m2 (UCUM writes `har`; `ha` is the symbol SI accepts and statistics use) |
| `Wh` | watt-hour, 3600 J |
| `MWh`, `GWh`, `TWh`, `PWh` | megawatt-, gigawatt-, terawatt- and petawatt-hour, in the style of `kWh` (UCUM writes `kW.h`): energy statistics publish in TWh |

The tonne takes only `k`, `M` and `G`; the time units take no prefix, as in UCUM.

**A calendar year is not a number in `a`.** A value that names a year of the calendar (the year a statistic is for) is a value of the type `year` (SPEC.md 3), and a month of the calendar is a `month`; neither has a unit. A number in `a` or `mo` is a length of time. **An annual series** (one value per country per year) is an amount over the period its key names, so its unit is the amount's (`Mt`), and "per year" belongs in the function's label: no rate is needed. A rate of physical units (`kg/s`, `t/a`) cannot be written in this revision (section 1); it is planned for `spec-0.8`.

Units of time in formulas (SPEC.md 15.10): `s`, `min`, `h`, `d` and `wk` are exact durations, and a date or instant moves by them; `mo` and `a` never move a date or an instant and never convert, because a Julian month or year is not a step of the calendar (`add_months` is). On a `year` or `month` label they are the step: `y - 1 a` is the year before `y`, and `m + 1 mo` the month after `m` (SPEC.md 15.8); a bare number there is refused as ambiguous.

### 2.7 Not listed

Since `spec-0.7.3`. These strings are left out on purpose; a client's error may suggest the listed spelling (SPEC.md 10.2 gives only the code, `E_CANON_UNIT`):

| Not listed | Why | Write instead |
|---|---|---|
| tesla `T` and every prefixed form | Under UCUM's case-sensitive form `MT` is a megatesla: listing it would accept the most common wrong spelling of the megatonne without complaint | `Mt` for megatonnes |
| `t` with any prefix but `k`, `M`, `G` (`mt`, `ct`, ...) | Under UCUM `mt` is a millitonne, that is a kilogram; `mt` is a common wrong spelling of the megatonne | `Mt`, or `kg` |
| siemens `S` and henry `H`, with their prefixes | They differ from `s` (second) and `h` (hour) only in case (`mS` and `ms`) | — |
| `l`, UCUM's lowercase litre | One spelling per meaning | `L` |
| `a_j`, `a_t`, `a_g`, `mo_j`, `mo_g` | One spelling per meaning; `a` is UCUM's `a_j` | `a`, `mo` |
| `ppt` | Two meanings (10^-12, and parts per thousand) | `permille`, or a number in `1` |
| UCUM's own spellings of units listed otherwise (`Cel`, `%`, `kW.h`, `[ppm]`, `har`) | One spelling per meaning | `degC`, `percent`, `kWh`, `ppm`, `ha` |
| UCUM annotations (`Mt{CO2}`) and any unit grammar (`kg.m`, `kg/a`, `Mt CO2`) | Annotations would make free text into units, and in UCUM `{CO2}` means nothing, so `Mt{CO2}` is `Mt` | the unit, with the substance in the function's label |
| `eV` and other units that SI does not name | Not SI units; each can be added by a revision when a source needs it | — |

The list stays closed: only a revision of this specification adds a unit.

## 3. Resolving a unit

The unit of one cell's value is found from the descriptor and the cell's arguments. A receipt carries both, the descriptor through `cell.fn_hash`.

Resolution is a client convenience. Verification (SPEC.md 10.1) never resolves units, and a receipt whose unit cannot be resolved verifies like any other.

`resolve(descriptor, cell)` checks, in this order, and reports the first failure:

1. the cell: structure, then canonical form (SPEC.md 4.4);
2. that the descriptor hashes to `cell.fn_hash` (`E_FN_HASH_MISMATCH`);
3. the descriptor: structure, then canonical form (SPEC.md 7), as in verification step 7.1;
4. substitution into the return unit, as below. For a rate, `of` is resolved before `per`.

Only the arguments the return unit refers to are examined. A referenced argument the cell does not bind is `E_ARG_MISSING`, and one bound with a type other than `string` is `E_ARG_TYPE`. Other arguments are not checked against the signature; verification step 7.2 does that.

- A literal resolves to itself.
- An argument reference resolves to that argument's value in the cell. The value must be a literal unit from section 2, or a rate's resolved form as above, otherwise `E_CANON_UNIT`.
- A rate resolves to `<of>/<per>`, each side resolved as above. `of` must resolve to a currency code, and `per` to a currency code or `shares`, otherwise `E_CANON_UNIT`. `{"of": "USD", "per": "EUR"}` resolves to `USD/EUR`, meaning US dollars per euro, and `{"of": "USD", "per": "shares"}` to `USD/shares`, meaning US dollars per share.
- A whole-unit argument reference (not one inside a rate) may take a rate's resolved form as its value, `<of>/<per>`. That value has exactly one `/`: its side before the `/` is a currency code, and its side after it is a currency code or `shares`. This is the one place a unit string is split, at its single `/`, and only on resolution. A listed literal that contains `/` (`m/s`, `km/h`, `W/m2`) is a literal and is not split. A value with two `/`, an empty side, or a side not allowed there is `E_CANON_UNIT`. In a signature a rate is still only the object form, so the string `"USD/shares"` as a literal is `E_CANON_UNIT`.
- A referenced argument that is a slice marker cannot be resolved (`E_SLICE`).
- A function whose return type is not `number` has no unit; the result is null.

The resolved string is for display and comparison. It is not hashed, and it is not a unit that may be written in a signature.

## 4. Seed sources

The seed sources' quantities and their units:

| Source | Quantity | Unit |
|---|---|---|
| European Central Bank | reference rate | `{"of": {"arg": "quote"}, "per": "EUR"}`, withdrawn currencies included |
| ONS | CPI, CPIH | `index:2015=100` |
| ONS | inflation rate | `percent` |
| ONS | CPI item weights | `permille` |
| Open-Meteo | temperature | `degC` |
| Open-Meteo | precipitation, snowfall | `mm`, `cm` |
| Open-Meteo | wind speed | `km/h` or `m/s` |
| Open-Meteo | surface pressure | `hPa` |
| Open-Meteo | shortwave radiation | `W/m2` |
| Companies House | counts | `count` |
| Companies House | share capital | a currency code, or `{"arg": …}` |

Dates, such as incorporation dates, are values of type `date` and have no unit. So are values of the types `integer`, `year` and `month` (since `spec-0.7.3`): a counting number of type `integer` takes no unit, and a calendar year or month is a key, not a quantity.

## 5. Changes

- `spec-0.7.3`: the SI units with UCUM's 20 prefixes (section 2.5, 492 strings), the tonnes `t`, `kt`, `Mt` and `Gt`, the durations `wk`, `mo` and `a`, the fixed symbols `m2`, `km2`, `m3`, `ha`, `Wh`, `MWh`, `GWh`, `TWh` and `PWh` (section 2.6), and `ppm` and `ppb` (section 2.3): 510 literals, 727 in all. What is left out, and why, is section 2.7. No existing unit changes meaning, and no hash changes: a unit is part of a hash only in a descriptor that uses it. A client before `spec-0.7.3` refuses a descriptor that uses a new unit with `E_CANON_UNIT`, and so fails safe.
- `spec-0.6.2`: `shares` (count) and `pure` (dimensionless) added; a rate's `per` may be `shares`; a whole-unit argument reference may resolve to a rate's form `<of>/<per>` (section 3). No existing unit changes meaning, and no hash changes: a unit is part of a hash only in a descriptor that uses it.
- `spec-0.4.0`: `min`, `h`, `d`, `km` and `deg` added. No other change; no hash changes, since a unit is
  part of a hash only in a descriptor that uses it.
- `spec-0.2.0`: first version, including `mm`, `cm`, `km/h`, `hPa`, `W/m2` and `permille` for the seed sources.
