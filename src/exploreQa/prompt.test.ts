import { describe, expect, it } from "vitest";
import { pickCatalogPois } from "./prompt";
import type { PoiRecord } from "../types";

function poi(partial: Partial<PoiRecord> & { name: string }): PoiRecord {
  return {
    poi_id: partial.poi_id ?? partial.name,
    name: partial.name,
    city_code: "330100",
    city_name: "杭州市",
    province_name: "浙江省",
    latitude: 30,
    longitude: 120,
    address: partial.address ?? "",
    types: "",
    cover_url: "",
    parent_id: "",
    scenic_level: partial.scenic_level ?? "",
    rating: partial.rating ?? "",
    open_time: "",
    tel: "",
    website: "",
    district_code: "",
    district_name: partial.district_name ?? "",
    favorited: partial.favorited ?? false,
    visited: partial.visited ?? false,
    spot_id: null,
  };
}

describe("pickCatalogPois", () => {
  it("prefers current district then scenic level", () => {
    const list = [
      poi({ name: "远郊小山", scenic_level: "3A景区", rating: "4.9" }),
      poi({ name: "西湖", scenic_level: "5A景区", district_name: "西湖区", rating: "4.7" }),
      poi({ name: "西溪", scenic_level: "4A景区", district_name: "西湖区", rating: "4.8" }),
    ];
    const picked = pickCatalogPois(list, "西湖区", "", 2);
    expect(picked.map((item) => item.name)).toEqual(["西湖", "西溪"]);
  });
});
