import { describe, expect, it } from "vitest";
import { comparePoiPopularity, isNonNaturePoi, validPois } from "./poiKind";
import type { PoiRecord } from "./types";

function poi(partial: Partial<PoiRecord> & { name: string }): PoiRecord {
  return {
    poi_id: partial.poi_id ?? partial.name,
    name: partial.name,
    city_code: "320583",
    city_name: "昆山市",
    province_name: "江苏省",
    latitude: partial.latitude ?? 31.47,
    longitude: partial.longitude ?? 120.98,
    address: partial.address ?? "",
    types: partial.types ?? "",
    cover_url: partial.cover_url ?? "",
    parent_id: "",
    scenic_level: partial.scenic_level ?? "",
    rating: partial.rating ?? "",
    open_time: "",
    tel: "",
    website: "",
    district_code: "",
    district_name: "",
    favorited: false,
    visited: false,
    spot_id: null,
  };
}

describe("non-nature POIs", () => {
  it("drops village committees even if Amap tagged them as scenic", () => {
    const committee = poi({
      name: "昆山市周市镇新镇村村民委员会",
      types: "风景名胜;风景名胜",
    });
    expect(isNonNaturePoi(committee)).toBe(true);
    expect(validPois([committee, poi({ name: "周庄古镇", types: "风景名胜" })]).map((item) => item.name)).toEqual([
      "周庄古镇",
    ]);
  });

  it("drops residential compounds even if Amap tagged them as scenic", () => {
    const compound = poi({
      name: "新城香悦花园",
      types: "风景名胜;风景名胜",
    });
    expect(isNonNaturePoi(compound)).toBe(true);
    expect(
      isNonNaturePoi(
        poi({
          name: "万科金色家园",
          types: "商务住宅;住宅区;住宅小区",
        }),
      ),
    ).toBe(true);
    expect(validPois([compound, poi({ name: "周庄古镇", types: "风景名胜" })]).map((item) => item.name)).toEqual([
      "周庄古镇",
    ]);
  });

  it("drops companies, hotels and ads even if Amap tagged them as scenic", () => {
    expect(
      isNonNaturePoi(
        poi({
          name: "上海中油白鹤石油燃气有限公司",
          types: "风景名胜;风景名胜",
        }),
      ),
    ).toBe(true);
    expect(
      isNonNaturePoi(
        poi({
          name: "枫渡酒店(花溪公园花桥地铁站店)",
          types: "风景名胜;公园广场;公园",
        }),
      ),
    ).toBe(true);
    expect(isNonNaturePoi(poi({ name: "心悦广告", types: "风景名胜" }))).toBe(true);
    expect(isNonNaturePoi(poi({ name: "荷花池", types: "风景名胜;湖泊" }))).toBe(false);
  });

  it("drops crab restaurants but keeps the lake and real parks", () => {
    expect(
      isNonNaturePoi(
        poi({
          name: "阳澄湖大闸蟹",
          types: "风景名胜;风景名胜",
        }),
      ),
    ).toBe(true);
    expect(isNonNaturePoi(poi({ name: "阳澄湖", types: "风景名胜;湖泊" }))).toBe(false);
    expect(
      isNonNaturePoi(
        poi({
          name: "花桥中央公园",
          types: "体育休闲服务;公园广场;公园",
        }),
      ),
    ).toBe(false);
    expect(
      isNonNaturePoi(
        poi({
          name: "花桥",
          types: "地名地址信息;热点地名;热点地名",
        }),
      ),
    ).toBe(true);
  });

  it("drops service areas, parking, training and logistics even if tagged scenic", () => {
    expect(
      isNonNaturePoi(
        poi({
          name: "千灯服务区",
          types: "风景名胜;风景名胜",
        }),
      ),
    ).toBe(true);
    expect(
      isNonNaturePoi(
        poi({
          name: "陆家镇陆家社区碧湖苑地上停车场",
          types: "交通设施服务;停车场;公共停车场",
        }),
      ),
    ).toBe(true);
    expect(
      isNonNaturePoi(
        poi({
          name: "上海前纪叉车培训(陆家镇店)",
          types: "科教文化服务;培训机构;培训机构",
        }),
      ),
    ).toBe(true);
    expect(
      isNonNaturePoi(
        poi({
          name: "跨越速运昆山陆家分拨(普洛斯物流园)",
          types: "公司企业;公司;物流仓储",
        }),
      ),
    ).toBe(true);
    expect(isNonNaturePoi(poi({ name: "花溪公园", types: "风景名胜;公园广场;公园" }))).toBe(false);
    expect(isNonNaturePoi(poi({ name: "周庄古镇", types: "风景名胜;风景名胜" }))).toBe(false);
  });
});

describe("comparePoiPopularity", () => {
  it("puts higher scenic level and rating first", () => {
    const list = [
      poi({ name: "小公园", rating: "4.1" }),
      poi({ name: "名湖", scenic_level: "5A景区", rating: "4.6" }),
      poi({ name: "热门公园", rating: "4.8", cover_url: "https://example.com/p.jpg" }),
    ];
    expect([...list].sort(comparePoiPopularity).map((item) => item.name)).toEqual([
      "名湖",
      "热门公园",
      "小公园",
    ]);
  });
});
