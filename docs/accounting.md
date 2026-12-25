# Accounting definitions

The rules are in [`mappings/statements.toml`](../mappings/statements.toml). This page explains the choices behind them.

## Computed lines

| Line | Definition | What to watch |
| --- | --- | --- |
| EBITDA | Operating profit plus depreciation and amortisation | Not adjusted for one-off items, so it can differ from the figure a company promotes |
| Depreciation and amortisation | From the income statement if tagged, otherwise from the cash flow statement | Some companies tag only a total that includes impairment. The trace says when that total is used |
| Net debt | Non-current and current borrowings, plus lease liabilities, less cash | Empty unless both borrowings lines are tagged. Pensions and short-term investments are left out |
| Trade working capital | Inventories plus trade receivables less trade payables | Some companies tag trade and other balances together |
| Capital expenditure | Purchases of property, plant and equipment, plus intangible assets | Acquisitions of businesses are not included |
| Free cash flow | Cash flow from operations less capital expenditure | Before lease repayments. Interest is wherever the company reports it |

## Swedish accounts

The accounts of a single Swedish company are the basis for its tax, which adds lines that IFRS groups do not have:

| Line | What it means |
| --- | --- |
| Profit before tax | Comes after appropriations, such as group contributions and changes in untaxed reserves. It can differ a lot from operating profit |
| Untaxed reserves | Profit set aside before tax. Analysts often count the part after tax as equity. nordfilings shows the filed line and does not adjust equity |
| Restricted and unrestricted equity | Only unrestricted equity can be paid out as dividends |
| Provisions | Shown on their own, because Swedish accounts do not count them as liabilities |

## Signs

Values keep the sign of the IFRS taxonomy. Costs and purchases are positive numbers, and the formulas subtract them.
A company that files a cost as a negative number breaks an identity, and the check reports the likely sign error.

The check also says when a line that is zero in the filing would explain the difference. In the Norwegian register a
zero can mean that a total was left out.

## Checks and rounding

A statement in millions rarely adds up to the last digit, because each line is rounded on its own. XBRL records the
rounding: `decimals = -6` means the number is correct to the nearest million, so the true value is at most 500,000
away. A check adds those margins over all its terms and allows no more than that.

For example, gross profit of 401, revenue of 1,000 and cost of sales of 600, all in millions, are off by 1. The
allowance is 3 × 0.5 = 1.5, so the check holds. With gross profit of 402 it fails.

This is the interval method of [Calculations 1.1](https://www.xbrl.org/Specification/calculation-1.1/REC-2023-02-22/calculation-1.1-REC-2023-02-22.html).

A check runs only when the report tags every number in it. The exception is the split of equity and liabilities in Swedish
reports, which leave out headings without an amount. If a check has several forms, for example with and without
assets held for sale, one form that holds is enough.

## Repeated and contradicting facts

A number can be tagged several times, such as 1,250 million in the summary and 1,250.4 million in the notes. These
agree within their rounding, so the most precise one is used. If they do not agree, the number is withheld, and so is
everything computed from it.

## Restated

A number is marked as restated when a later report gives a different one for the same year, rounding cannot explain
the gap, and both reports used the same rule. A switch to another tag is a change of presentation and is not marked.

## Fiscal years

A year is a period of 350 to 380 days with at least three mapped lines, which covers calendar years, broken fiscal
years and 52 or 53 week years. A new company, or one that moves its year end, files a longer or shorter period of up to
18 months. It is used when a report has no full year with the same end, and the interface shows its length.

Interim reports are stored but not used. The index lists some of them next to the annual reports. They are recognised by
their comparison: an interim report compares with the same months of the year before, an annual report with a full year.

If a company changes its reporting currency, each year is shown in the currency of the latest report that covers it.
Amounts are never converted.
